-- The default list of players: who is here, at the top right of the screen, with what
-- each player's leaderstats hold in columns beside the names, and grouped by team where
-- the place has teams. Tab shows it and takes it away, and so does its cross. It looks as
-- Studio's does, by observation. Original work, written against the engine's own script API.

local GuiService = game:GetService("GuiService")
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local StarterGui = game:GetService("StarterGui")
local Teams = game:GetService("Teams")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer
-- What a place's scripts say of the list, and are told of it.
local config = game:GetService("CoreGuiConfiguration").PlayerListConfiguration
local playerGui = player:WaitForChild("PlayerGui")

-- Sizes in pixels: a player's row and a team's, the space over the first row without and
-- with the names of the stats, and under the last one.
local ROW, TEAM_ROW = 40, 24
local TOP, TOP_WITH_STATS, BOTTOM = 18, 38, 6
-- How wide the list is with no stat, what each adds, how wide a stat's column is, and what
-- is right of the last one in a row. A row ends short of the list, by more for each stat.
local WIDTH, WIDER, STAT, RIGHT = 165, 77, 64, 16
-- What the list leaves of the screen's width.
local LEAVES = 313
-- Where the names of teams and players begin.
local TEAM_NAME, PLAYER_NAME = 16, 39
local EDGE = 5
-- The most columns, and how much of the screen's height the list takes at most.
local MOST_STATS = 4
local TALLEST = 0.5
-- A touch screen whose shorter side is no longer than this starts with the list closed.
local SMALL_SCREEN = 500
-- However much changes at once, a frame makes only so many labels and looks through only
-- so many players' stats; the next goes on. What only changed is shown ten times a second.
local MADE_A_FRAME = 12
local LOOKED_A_FRAME = 10
local EVERY = 0.1

local BACK, DARK, LIGHT = Color3.fromRGB(18, 18, 21), Color3.fromRGB(32, 34, 39), Color3.fromRGB(247, 247, 248)
local HEADING = Color3.fromRGB(188, 190, 200)
local FONT = Font.fromEnum(Enum.Font.BuilderSansMedium)

-- What is known of each player here, by the player.
local people = {}
-- The row that heads each team, by the team, and under NEUTRAL that of the rest.
local NEUTRAL = {}
local headers = {}
local gui, back, head, list
-- The button in the top bar that opens and closes the list, and how wide it is.
local bar, button
local BUTTON = 44
-- How far the button is from the edge of the screen where nothing is before it.
local FIRST = 12
-- Whether something shown may have changed, and how many labels this frame may still make.
local dirty = true
local budget = 0
-- What Tab or a script last asked for; nil until then.
local open = if config.Open then nil else false
-- What `Open` was last set to here.
local told = nil

local function touch()
	dirty = true
end

-- ----- What there is to show -----

local function disconnect(links)
	for _, link in links do
		link:Disconnect()
	end
	table.clear(links)
end

-- Looks through a player's leaderstats, and listens for what would change them.
local function look(person)
	person.stale = false
	disconnect(person.statLinks)
	person.stats = {}
	local function stale()
		person.stale = true
	end
	local function listen(signal, what)
		table.insert(person.statLinks, signal:Connect(what))
	end
	local holder = person.player:FindFirstChild("leaderstats")
	if not holder then
		return
	end
	listen(holder.ChildAdded, stale)
	listen(holder.ChildRemoved, stale)
	for _, value in holder:GetChildren() do
		if value:IsA("ValueBase") then
			local stat = { name = value.Name, value = value, primary = false, priority = 0 }
			for _, mark in value:GetChildren() do
				if mark:IsA("ValueBase") then
					listen(mark:GetPropertyChangedSignal("Value"), stale)
					listen(mark:GetPropertyChangedSignal("Name"), stale)
					if mark.Name == "IsPrimary" then
						stat.primary = mark.Value == true
					elseif mark.Name == "Priority" then
						stat.priority = tonumber(mark.Value) or 0
					end
				end
			end
			table.insert(person.stats, stat)
			listen(value:GetPropertyChangedSignal("Value"), touch)
			listen(value:GetPropertyChangedSignal("Name"), stale)
			listen(value.ChildAdded, stale)
			listen(value.ChildRemoved, stale)
		end
	end
end

local joined = 0
local function add(new)
	if people[new] then
		return
	end
	joined += 1
	local person = { player = new, order = joined, stale = true, stats = {}, links = {}, statLinks = {} }
	people[new] = person
	local function listen(signal, what)
		table.insert(person.links, signal:Connect(what))
	end
	for _, property in { "Team", "Neutral", "DisplayName" } do
		listen(new:GetPropertyChangedSignal(property), touch)
	end
	local function stale()
		person.stale = true
	end
	-- A folder may be given its name once it is there.
	local function onChild(child)
		stale()
		listen(child:GetPropertyChangedSignal("Name"), stale)
	end
	listen(new.ChildAdded, onChild)
	listen(new.ChildRemoved, stale)
	for _, child in new:GetChildren() do
		onChild(child)
	end
end

local function remove(old)
	local person = people[old]
	if not person then
		return
	end
	people[old] = nil
	disconnect(person.links)
	disconnect(person.statLinks)
	if person.row then
		person.row.frame:Destroy()
	end
	touch()
end

local function addTeam(team)
	touch()
	if team:IsA("Team") then
		team:GetPropertyChangedSignal("Name"):Connect(touch)
		team:GetPropertyChangedSignal("TeamColor"):Connect(touch)
	end
end

-- The stats to show, the first of them the one players are sorted by: a primary one, then
-- the higher priority, then the one that was there first.
local function columnsOf(everyone)
	local columns, byName = {}, {}
	for _, person in everyone do
		for _, stat in person.stats do
			local column = byName[stat.name]
			if not column then
				column = { name = stat.name, order = #columns, primary = false, priority = stat.priority }
				byName[stat.name] = column
				table.insert(columns, column)
			end
			column.primary = column.primary or stat.primary
			column.priority = math.max(column.priority, stat.priority)
		end
	end
	table.sort(columns, function(a, b)
		if a.primary ~= b.primary then
			return a.primary
		elseif a.priority ~= b.priority then
			return a.priority > b.priority
		end
		return a.order < b.order
	end)
	for index = #columns, MOST_STATS + 1, -1 do
		columns[index] = nil
	end
	return columns
end

local function isNumber(value)
	return type(value) == "number" and value == value
end

-- Numbers from the greatest down, then the rest as text, then who has no such stat.
local function isBefore(a, b)
	local x, y = a.values[1], b.values[1]
	if x ~= y then
		if isNumber(x) and isNumber(y) then
			return x > y
		end
		local kindX = if isNumber(x) then 0 elseif x ~= nil then 1 else 2
		local kindY = if isNumber(y) then 0 elseif y ~= nil then 1 else 2
		if kindX ~= kindY then
			return kindX < kindY
		end
		local textX, textY = tostring(x), tostring(y)
		if textX ~= textY then
			return textX < textY
		end
	end
	return a.order < b.order
end

local SHORT = { { 1e9, "B" }, { 1e6, "M" }, { 1e3, "K" } }

local function withCommas(text)
	local digits, tail = string.match(text, "^(%-?%d+)(.*)$")
	if not digits then
		return text
	end
	local count
	repeat
		digits, count = string.gsub(digits, "^(%-?%d+)(%d%d%d)", "%1,%2")
	until count == 0
	return digits .. tail
end

-- A number of up to six characters as it is, and a longer one cut short: to a whole number
-- from a hundred up, and to one place after the point below.
local function shown(value)
	if value == nil then
		return "-"
	elseif not isNumber(value) or math.abs(value) == math.huge then
		return tostring(value)
	end
	local text = if value % 1 == 0 and math.abs(value) < 1e15 then string.format("%d", value) else tostring(value)
	if #text <= 6 then
		return withCommas(text)
	end
	local size, unit = math.abs(value), ""
	for _, step in SHORT do
		if size >= step[1] then
			size, unit = size / step[1], step[2]
			break
		end
	end
	local cut = if size >= 100 then math.floor(size) else math.floor(size * 10) / 10
	local sign = if value < 0 and cut > 0 then "-" else ""
	local whole = if cut % 1 == 0 then string.format("%.0f", cut) else string.format("%.1f", cut)
	return sign .. withCommas(whole) .. unit
end

-- ----- The labels -----

local function label(parent, align, color, size)
	budget -= 1
	local made = Instance.new("TextLabel")
	made.BackgroundTransparency = 1
	made.FontFace = FONT
	made.TextColor3 = color
	made.TextSize = size
	made.TextTruncate = Enum.TextTruncate.AtEnd
	made.TextXAlignment = align
	made.Parent = parent
	return made
end

-- Writes texts into a line of labels, making those it lacks. Only what changed is set.
-- Gives false if some are left for the next frame.
local function fill(line, texts, count)
	for index = 1, math.max(count, #line.cells) do
		local cell = line.cells[index]
		if not cell then
			if budget <= 0 then
				return false
			end
			local at = label(line.frame, Enum.TextXAlignment.Center, line.ink, line.size)
			at.Name = "Stat" .. index
			at.Size = UDim2.new(0, STAT, 1, 0)
			cell = { label = at }
			line.cells[index] = cell
		end
		-- The columns end at the right.
		local x = -RIGHT - STAT * (count - index + 1)
		if cell.x ~= x then
			cell.x = x
			cell.label.Position = UDim2.new(1, x, 0, 0)
		end
		local text = if index <= count then texts[index] else ""
		if cell.text ~= text then
			cell.text = text
			cell.label.Text = text
		end
	end
	if line.count ~= count then
		line.count = count
		line.title.Size = UDim2.new(1, -line.from - (if count > 0 then RIGHT + STAT * count else 0), 1, 0)
	end
	return true
end

-- A line of the list: a title that begins at `from`, and the cells of the stats.
local function makeLine(name, from, size, ink)
	local frame = Instance.new("Frame")
	frame.Name = name
	frame.BackgroundTransparency = 1
	frame.BorderSizePixel = 0
	local title = label(frame, Enum.TextXAlignment.Left, ink, size)
	title.Name = "Title"
	title.Position = UDim2.fromOffset(from, 0)
	return { frame = frame, title = title, cells = {}, from = from, size = size, ink = ink }
end

local function makeRow(title, from, tall)
	local row = makeLine(title, from, 15, LIGHT)
	row.frame.Size = UDim2.new(1, 0, 0, tall)
	return row
end

-- A player's row is lighter under the mouse.
local function makePlayerRow(name)
	local row = makeRow(name, PLAYER_NAME, ROW)
	local frame = row.frame
	frame.BackgroundColor3 = Color3.new(1, 1, 1)
	frame.MouseEnter:Connect(function()
		frame.BackgroundTransparency = 0.83
	end)
	frame.MouseLeave:Connect(function()
		frame.BackgroundTransparency = 1
	end)
	return row
end

-- Puts a row at a height with its name and stats.
local function place(row, y, title, texts, count)
	if row.text ~= title then
		row.text = title
		row.title.Text = title
	end
	local whole = fill(row, texts, count)
	if row.y ~= y then
		row.y = y
		row.frame.Position = UDim2.fromOffset(0, y)
	end
	if row.frame.Parent ~= list then
		row.frame.Parent = list
	end
	return whole
end

local function make()
	gui = Instance.new("ScreenGui")
	gui.Name = "DefaultPlayerList"
	gui.ResetOnSpawn = false
	back = Instance.new("Frame")
	back.Name = "Back"
	back.AnchorPoint = Vector2.new(1, 0)
	back.Position = UDim2.new(1, -EDGE, 0, EDGE)
	back.BackgroundColor3 = BACK
	back.BackgroundTransparency = 0.3
	back.BorderSizePixel = 0
	back.Parent = gui
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0, 8)
	corner.Parent = back
	head = makeLine("Stats", 14, 13, HEADING)
	head.title.Text = "People"
	head.frame.Position = UDim2.fromOffset(0, TOP)
	head.frame.Size = UDim2.new(1, 0, 0, 16)
	head.frame.Parent = back
	local cross = Instance.new("TextButton")
	cross.Name = "Close"
	cross.BackgroundTransparency = 1
	cross.Text = ""
	cross.AutoButtonColor = false
	cross.Selectable = false
	cross.Position = UDim2.fromOffset(0, 0)
	cross.Size = UDim2.fromOffset(22, 22)
	for _, turned in { 45, -45 } do
		local bar = Instance.new("Frame")
		bar.Name = "Bar"
		bar.AnchorPoint = Vector2.new(0.5, 0.5)
		bar.Position = UDim2.fromOffset(11, 11)
		bar.Size = UDim2.fromOffset(13, 1)
		bar.BackgroundColor3 = LIGHT
		bar.BorderSizePixel = 0
		bar.Rotation = turned
		bar.Parent = cross
	end
	cross.Activated:Connect(function()
		open = false
	end)
	cross.Parent = back
	list = Instance.new("ScrollingFrame")
	list.Name = "List"
	list.BackgroundTransparency = 1
	list.BorderSizePixel = 0
	list.ScrollingDirection = Enum.ScrollingDirection.Y
	-- A gamepad's selection is for the place's own interface.
	list.Selectable = false
	list.Parent = back
	gui.Parent = playerGui
end

local function screen()
	local camera = workspace.CurrentCamera
	return if camera then camera.ViewportSize else Vector2.new(1280, 720)
end

-- ----- Putting it together -----

-- The players by team, each group in order. A place with no teams has one, with no head.
local function groupsOf(everyone)
	local teams = Teams:GetTeams()
	if #teams == 0 then
		return { { people = everyone } }
	end
	local groups, byTeam = {}, {}
	for _, team in teams do
		local group = { key = team, title = team.Name, color = team.TeamColor.Color, people = {} }
		byTeam[team] = group
		table.insert(groups, group)
	end
	local rest = { key = NEUTRAL, title = "Neutral", color = Color3.new(1, 1, 1), people = {} }
	for _, person in everyone do
		local team = if person.player.Neutral then nil else person.player.Team
		table.insert((team and byTeam[team] or rest).people, person)
	end
	if #rest.people > 0 then
		table.insert(groups, rest)
	end
	return groups
end

-- What heads the players of a group in each column. For those on no team it is the sum of
-- their numbers, and for a team nothing, as Studio has it.
local function totals(group, count)
	local texts = {}
	for index = 1, count do
		local sum = nil
		for _, person in group.people do
			local value = person.values[index]
			if group.key == NEUTRAL and isNumber(value) then
				sum = (sum or 0) + value
			end
		end
		texts[index] = shown(sum)
	end
	return texts
end

local function headerOf(group)
	local row = headers[group.key]
	if not row then
		if budget <= 0 then
			return nil
		end
		row = makeRow("Team", TEAM_NAME, TEAM_ROW)
		row.frame.BackgroundTransparency = 0.5
		headers[group.key] = row
	end
	if row.color ~= group.color then
		row.color = group.color
		row.frame.BackgroundColor3 = group.color
		-- Dark letters on a light colour.
		local light = group.color.R * 0.3 + group.color.G * 0.59 + group.color.B * 0.11
		row.ink = if light > 0.6 then DARK else LIGHT
		row.title.TextColor3 = row.ink
	end
	return row
end

-- Brings the whole list up to date, as far as this frame may. Gives false if some is left.
local function arrange()
	local everyone = {}
	for _, person in people do
		table.insert(everyone, person)
	end
	-- The player's own stats say the order, where players differ.
	table.sort(everyone, function(a, b)
		if (a.player == player) ~= (b.player == player) then
			return a.player == player
		end
		return a.order < b.order
	end)
	local columns = columnsOf(everyone)
	for _, person in everyone do
		local byName = {}
		for _, stat in person.stats do
			if byName[stat.name] == nil then
				byName[stat.name] = stat.value.Value
			end
		end
		person.values = {}
		for index, column in columns do
			person.values[index] = byName[column.name]
		end
	end

	local names = {}
	for index, column in columns do
		names[index] = column.name
	end
	local whole = fill(head, names, #columns)
	local y = 0
	local used = {}
	for _, group in groupsOf(everyone) do
		if group.key then
			used[group.key] = true
			local row = headerOf(group)
			if row then
				whole = place(row, y, group.title, totals(group, #columns), #columns) and whole
				for _, cell in row.cells do
					if cell.ink ~= row.ink then
						cell.ink = row.ink
						cell.label.TextColor3 = row.ink
					end
				end
			else
				whole = false
			end
			y += TEAM_ROW
		end
		table.sort(group.people, isBefore)
		for _, person in group.people do
			if not person.row and budget > 0 then
				person.row = makePlayerRow(person.player.Name)
			end
			if person.row then
				local texts = {}
				for index = 1, #columns do
					texts[index] = shown(person.values[index])
				end
				whole = place(person.row, y, person.player.DisplayName, texts, #columns) and whole
			else
				whole = false
			end
			y += ROW
		end
	end
	for key, row in headers do
		if not used[key] then
			row.frame:Destroy()
			headers[key] = nil
		end
	end

	local top = if #columns > 0 then TOP_WITH_STATS else TOP
	local short = math.max(#columns * 2 - 1, 0)
	local wide = math.max(math.min(WIDTH + #columns * WIDER, screen().X - LEAVES), WIDTH)
	local tall = math.min(y, math.floor(screen().Y * TALLEST))
	head.frame.Visible = #columns > 0
	head.frame.Size = UDim2.new(1, -short, 0, 16)
	back.Size = UDim2.fromOffset(wide, top + tall + BOTTOM)
	list.Position = UDim2.fromOffset(0, top)
	list.Size = UDim2.new(1, -short, 0, tall)
	list.CanvasSize = UDim2.fromOffset(0, y)
	list.ScrollBarThickness = if y > tall then 4 else 0
	return whole
end

-- The button in the top bar: a round one with three lines, each after a dot. It is always
-- there while the list may be, so a list that was closed can be opened by mouse or finger.
local function makeButton()
	bar = Instance.new("ScreenGui")
	bar.Name = "DefaultPlayerListButton"
	bar.ResetOnSpawn = false
	bar.ScreenInsets = Enum.ScreenInsets.TopbarSafeInsets
	bar.DisplayOrder = 1
	button = Instance.new("TextButton")
	button.Name = "Button"
	button.Text = ""
	button.AutoButtonColor = false
	button.Selectable = false
	button.AnchorPoint = Vector2.new(0, 0.5)
	button.Size = UDim2.fromOffset(BUTTON, BUTTON)
	button.BackgroundColor3 = BACK
	button.BackgroundTransparency = 0.08
	button.BorderSizePixel = 0
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(1, 0)
	corner.Parent = button
	for row = -1, 1 do
		local dot = Instance.new("Frame")
		dot.Name = "Dot"
		dot.AnchorPoint = Vector2.new(0.5, 0.5)
		dot.Position = UDim2.new(0.5, -8, 0.5, row * 6)
		dot.Size = UDim2.fromOffset(2, 2)
		dot.BackgroundColor3 = LIGHT
		dot.BorderSizePixel = 0
		dot.Parent = button
		local line = Instance.new("Frame")
		line.Name = "Line"
		line.AnchorPoint = Vector2.new(0.5, 0.5)
		line.Position = UDim2.new(0.5, 2, 0.5, row * 6)
		line.Size = UDim2.fromOffset(14, 2)
		line.BackgroundColor3 = LIGHT
		line.BorderSizePixel = 0
		line.Parent = button
	end
	button.Parent = bar
	bar.Parent = playerGui
end

-- The bar's insets begin after the host's own buttons, wherever they end.
local function placeButton()
	local x = if GuiService.TopbarInset.Min.X > 0 then 0 else FIRST
	if button.Position.X.Offset ~= x or button.Position.Y.Scale ~= 0.5 then
		button.Position = UDim2.new(0, x, 0.5, 0)
	end
end

-- A place may take the list off the screen.
local function isOn()
	local ok, on = pcall(function()
		return config.Enabled and StarterGui:GetCore("TopbarEnabled") and StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.PlayerList)
	end)
	return not ok or on
end

local function isOpen()
	if open ~= nil then
		return open
	end
	local size = screen()
	return UserInputService.PreferredInput ~= Enum.PreferredInput.Touch or math.min(size.X, size.Y) > SMALL_SCREEN
end

Players.PlayerAdded:Connect(add)
Players.PlayerRemoving:Connect(remove)
for _, one in Players:GetPlayers() do
	add(one)
end
Teams.ChildAdded:Connect(addTeam)
Teams.ChildRemoved:Connect(touch)
for _, team in Teams:GetChildren() do
	addTeam(team)
end

UserInputService.InputBegan:Connect(function(input, taken)
	if not taken and input.KeyCode == Enum.KeyCode.Tab and isOn() then
		open = not isOpen()
	end
end)

config:GetPropertyChangedSignal("Open"):Connect(function()
	if config.Open ~= told then
		told = config.Open
		open = told
	end
end)

makeButton()
button.Activated:Connect(function()
	if isOn() then
		open = not isOpen()
	end
end)

local since = EVERY
local size = nil
RunService.Heartbeat:Connect(function(dt)
	since += dt
	if config.Open == (told == nil or told) and told ~= isOpen() then
		told = isOpen()
		config.Open = told
	end
	local on = isOn()
	local show = on and isOpen()
	if bar.Enabled ~= on then
		bar.Enabled = on
	end
	placeButton()
	if gui and gui.Enabled ~= show then
		gui.Enabled = show
	end
	if not show then
		return
	end
	if screen() ~= size then
		size = screen()
		dirty = true
	end
	local looked = 0
	for _, person in people do
		if person.stale and looked < LOOKED_A_FRAME then
			looked += 1
			look(person)
			dirty = true
		end
	end
	if not dirty or since < EVERY then
		return
	end
	if not gui then
		make()
	end
	budget = MADE_A_FRAME
	dirty = false
	if arrange() then
		since = 0
	else
		-- The rest goes on in the next frame.
		dirty = true
	end
end)
