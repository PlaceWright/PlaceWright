-- The default list of players: who is here, at the top right of the screen, with what
-- each player's leaderstats hold in columns beside the names, and grouped by team where
-- the place has teams. Tab shows it and takes it away. Original work, written against the
-- engine's own script API.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local StarterGui = game:GetService("StarterGui")
local Teams = game:GetService("Teams")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer
local playerGui = player:WaitForChild("PlayerGui")

-- Sizes in pixels.
local ROW, GAP, HEAD = 26, 2, 20
local NAME, STAT = 160, 66
local EDGE = 8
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

local DARK, LIGHT = Color3.fromRGB(30, 32, 38), Color3.new(1, 1, 1)
local OWN = Color3.fromRGB(58, 84, 110)

-- What is known of each player here, by the player.
local people = {}
-- The row that heads each team, by the team, and under NEUTRAL that of the rest.
local NEUTRAL = {}
local headers = {}
local gui, back, head, list
local headCells = {}
-- Whether something shown may have changed, and how many labels this frame may still make.
local dirty = true
local budget = 0
-- What Tab last asked for; nil until then.
local open = nil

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

local SHORT = { { 1e15, "Q" }, { 1e12, "T" }, { 1e9, "B" }, { 1e6, "M" } }

local function shown(value)
	if value == nil then
		return "-"
	elseif not isNumber(value) or math.abs(value) == math.huge then
		return tostring(value)
	end
	for _, step in SHORT do
		if math.abs(value) >= step[1] then
			return string.format("%.2f", value / step[1]) .. step[2]
		end
	end
	local whole = if value % 1 == 0
		then string.format("%d", value)
		else (string.gsub(string.gsub(string.format("%.2f", value), "0+$", ""), "%.$", ""))
	local digits, rest = string.match(whole, "^(%-?%d+)(.*)$")
	local count
	repeat
		digits, count = string.gsub(digits, "^(%-?%d+)(%d%d%d)", "%1,%2")
	until count == 0
	return digits .. rest
end

-- ----- The labels -----

local function label(parent, x, width, align)
	budget -= 1
	local made = Instance.new("TextLabel")
	made.BackgroundTransparency = 1
	made.Position = UDim2.fromOffset(x, 0)
	made.Size = UDim2.new(0, width, 1, 0)
	made.TextColor3 = LIGHT
	made.TextSize = 15
	made.TextTruncate = Enum.TextTruncate.AtEnd
	made.TextXAlignment = align
	made.Parent = parent
	return made
end

-- Writes texts into a line of labels, making those it lacks. Only what changed is set.
-- Gives false if some are left for the next frame.
local function fill(cells, parent, texts, count)
	for index = 1, math.max(count, #cells) do
		local cell = cells[index]
		if not cell then
			if budget <= 0 then
				return false
			end
			local at = label(parent, NAME + (index - 1) * STAT, STAT - 6, Enum.TextXAlignment.Right)
			at.Name = "Stat" .. index
			cell = { label = at }
			cells[index] = cell
		end
		local text = if index <= count then texts[index] else ""
		if cell.text ~= text then
			cell.text = text
			cell.label.Text = text
		end
	end
	return true
end

local function makeRow(name, color, transparency)
	local frame = Instance.new("Frame")
	frame.Name = name
	frame.BackgroundColor3 = color
	frame.BackgroundTransparency = transparency
	frame.BorderSizePixel = 0
	frame.Size = UDim2.new(1, 0, 0, ROW)
	local title = label(frame, 8, NAME - 12, Enum.TextXAlignment.Left)
	title.Name = "Title"
	return { frame = frame, title = title, cells = {} }
end

-- Puts a row at a height with its name and stats.
local function place(row, y, title, texts, count)
	if row.text ~= title then
		row.text = title
		row.title.Text = title
	end
	local whole = fill(row.cells, row.frame, texts, count)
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
	back.BackgroundColor3 = DARK
	back.BackgroundTransparency = 0.35
	back.BorderSizePixel = 0
	back.Parent = gui
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0, 8)
	corner.Parent = back
	head = Instance.new("Frame")
	head.Name = "Stats"
	head.BackgroundTransparency = 1
	head.Position = UDim2.fromOffset(0, 4)
	head.Size = UDim2.new(1, 0, 0, HEAD)
	head.Parent = back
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
	local rest = { key = NEUTRAL, title = "Neutral", color = Color3.fromRGB(110, 114, 124), people = {} }
	for _, person in everyone do
		local team = if person.player.Neutral then nil else person.player.Team
		table.insert((team and byTeam[team] or rest).people, person)
	end
	if #rest.people > 0 then
		table.insert(groups, rest)
	end
	return groups
end

-- What a team has of each stat: the sum of its players' numbers.
local function totals(group, count)
	local texts = {}
	for index = 1, count do
		local sum = nil
		for _, person in group.people do
			local value = person.values[index]
			if isNumber(value) then
				sum = (sum or 0) + value
			end
		end
		texts[index] = if sum then shown(sum) else ""
	end
	return texts
end

local function headerOf(group)
	local row = headers[group.key]
	if not row then
		if budget <= 0 then
			return nil
		end
		row = makeRow("Team", group.color, 0.2)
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
	local whole = fill(headCells, head, names, #columns)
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
			y += ROW + GAP
		end
		table.sort(group.people, isBefore)
		for _, person in group.people do
			if not person.row and budget > 0 then
				local own = person.player == player
				person.row = makeRow(person.player.Name, if own then OWN else DARK, if own then 0.3 else 0.6)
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
			y += ROW + GAP
		end
	end
	for key, row in headers do
		if not used[key] then
			row.frame:Destroy()
			headers[key] = nil
		end
	end

	local top = if #columns > 0 then HEAD + 4 else 4
	local tall = math.min(math.max(y - GAP, 0), math.floor(screen().Y * TALLEST))
	head.Visible = #columns > 0
	back.Size = UDim2.fromOffset(NAME + #columns * STAT, top + tall + 4)
	list.Position = UDim2.fromOffset(0, top)
	list.Size = UDim2.new(1, 0, 0, tall)
	list.CanvasSize = UDim2.fromOffset(0, y - GAP)
	list.ScrollBarThickness = if y - GAP > tall then 4 else 0
	return whole
end

-- A place may take the list off the screen.
local function isOn()
	local ok, on = pcall(function()
		return StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.PlayerList)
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

local since = EVERY
local height = 0
RunService.Heartbeat:Connect(function(dt)
	since += dt
	local show = isOn() and isOpen()
	if gui and gui.Enabled ~= show then
		gui.Enabled = show
	end
	if not show then
		return
	end
	if screen().Y ~= height then
		height = screen().Y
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
