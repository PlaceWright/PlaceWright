-- The default control script: the keyboard, a gamepad, fingers or clicks walk and jump
-- the local player's character. Original work, written against the engine's own script
-- API.
--
-- W, A, S, D and the up and down arrows walk, relative to the camera, and Space jumps. On
-- a gamepad the left stick walks and A jumps. On a touch screen a thumbstick comes up
-- where the lower left is touched, with a button to jump at the right. What is held
-- jumps again on landing. What a finger sees looks as Studio's does, by observation.
--
-- Keys and gamepads go through ContextActionService and are passed on, so a place that
-- binds the same inputs and sinks them takes them from here.

local ContextActionService = game:GetService("ContextActionService")
local GuiService = game:GetService("GuiService")
local PathfindingService = game:GetService("PathfindingService")
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer
local module = require(script.Parent:WaitForChild("PlayerModule")):GetControls()
local settings = UserSettings():GetService("UserGameSettings")

-- Where in a frame the controls are read: before the camera moves.
local RENDER_PRIORITY = 100
-- A stick pushed less than this does not walk.
local DEAD_ZONE = 0.2
-- The shorter side of a screen that counts as a phone's, in pixels. On a larger one the
-- thumbstick is twice as large.
local SMALL_SCREEN = 500
-- How wide the thumbstick is on a phone, and how far its middle is from the corner; the
-- same of its knob while a finger is on it.
local STICK, STICK_AT, KNOB = 74, Vector2.new(66, 56), 44
-- The dots from where the finger came down to the knob: how wide, how far apart, how many.
local DOT, DOT_APART, DOTS = 9, 14.4, 6
-- The jump button on a phone and on a larger screen, and its corner from that of the screen.
local JUMP_SMALL, JUMP_SMALL_AT = 70, Vector2.new(95, 90)
local JUMP_LARGE, JUMP_LARGE_AT = 120, Vector2.new(170, 210)
-- How far a thumb goes for a full stride, as a share of the thumbstick's size.
local REACH = 0.5
-- The part of the screen that a thumb may walk in, from the lower left corner.
local WALK_AREA = UDim2.fromScale(0.4, 0.67)
-- A point on the way to a place that was clicked is reached this near to it, in studs.
-- After so many seconds without getting nearer to it another way is looked for, a few
-- times at the most.
local REACHED = 0.8
local GIVE_UP = 1.5
local MOST_TRIES = 3
-- How far away a click reaches, and how far ahead a step is looked for.
local CLICK_REACH = 1000
local LOOK_AHEAD = 2.5

local WHITE = Color3.new(1, 1, 1)
local BLACK = Color3.new(0, 0, 0)

local humanoid = nil
-- Whether the last frame steered the character, so that it is stopped once when the
-- place takes the controls away.
local steering = false

-- What each device asks for: X to the right, Z back.
local keys = { forward = 0, back = 0, left = 0, right = 0 }
local jumpKeys = {}
local stick = Vector3.zero
local gas, brake = 0, 0
local thumb = Vector3.zero
local jumpTouch = nil
-- The way to the place that was clicked: its `goal`, its `points`, which of them is `next`,
-- and how often it was looked for.
local walk = nil
local nearest, stuck = math.huge, 0

-- ----- Keys and gamepads -----

local function bindKey(name, action)
	ContextActionService:BindActionAtPriority("default" .. name, function(_, state)
		keys[name] = if state == Enum.UserInputState.Begin then 1 else 0
		return Enum.ContextActionResult.Pass
	end, false, Enum.ContextActionPriority.Medium.Value, action)
end

local function trigger(set)
	return function(_, state, input)
		set(if state == Enum.UserInputState.Cancel then 0 else input.Position.Z)
		return Enum.ContextActionResult.Pass
	end
end

local function bindDevices()
	local priority = Enum.ContextActionPriority.Medium.Value
	bindKey("forward", Enum.PlayerActions.CharacterForward)
	bindKey("back", Enum.PlayerActions.CharacterBackward)
	bindKey("left", Enum.PlayerActions.CharacterLeft)
	bindKey("right", Enum.PlayerActions.CharacterRight)
	ContextActionService:BindActionAtPriority("defaultjump", function(_, state, input)
		if state == Enum.UserInputState.Cancel then
			jumpKeys = {}
		else
			jumpKeys[input.KeyCode] = if state == Enum.UserInputState.Begin then true else nil
		end
		return Enum.ContextActionResult.Pass
	end, false, priority, Enum.PlayerActions.CharacterJump, Enum.KeyCode.ButtonA)
	ContextActionService:BindActionAtPriority("defaultstick", function(_, state, input)
		local at = input.Position
		local pushed = math.min(Vector2.new(at.X, at.Y).Magnitude, 1)
		if state == Enum.UserInputState.Cancel or pushed < DEAD_ZONE then
			stick = Vector3.zero
		else
			-- From nothing at the edge of the dead zone to a full stride at the rim.
			local stride = (pushed - DEAD_ZONE) / (1 - DEAD_ZONE)
			stick = Vector3.new(at.X, 0, -at.Y).Unit * stride
		end
		return Enum.ContextActionResult.Pass
	end, false, priority, Enum.KeyCode.Thumbstick1)
	-- The triggers drive a vehicle.
	ContextActionService:BindActionAtPriority("defaultgas", trigger(function(value)
		gas = value
	end), false, priority, Enum.KeyCode.ButtonR2)
	ContextActionService:BindActionAtPriority("defaultbrake", trigger(function(value)
		brake = value
	end), false, priority, Enum.KeyCode.ButtonL2)
end

local function forget()
	keys = { forward = 0, back = 0, left = 0, right = 0 }
	jumpKeys = {}
end

-- ----- Fingers -----

local touchGui, controls, area, base, knob, trail, jumpButton
local dots = {}
local walkTouch, centre = nil, nil
local touchMode = nil

-- A disc about a point of its parent, of a colour that shows through.
local function disc(class, name, parent, size, color, transparency)
	local made = Instance.new(class)
	made.Name = name
	made.AnchorPoint = Vector2.new(0.5, 0.5)
	made.Position = UDim2.fromScale(0.5, 0.5)
	made.Size = UDim2.fromOffset(size, size)
	made.BackgroundColor3 = color
	made.BackgroundTransparency = transparency
	made.BorderSizePixel = 0
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0.5, 0)
	corner.Parent = made
	made.Parent = parent
	return made
end

-- A ring round a disc, so far from its edge.
local function ring(round, apart, thickness, color, transparency)
	local made = Instance.new("UIStroke")
	made.Color = color
	made.Transparency = transparency
	made.Thickness = thickness
	made.BorderOffset = UDim.new(apart / round.Size.X.Offset, 0)
	made.ApplyStrokeMode = Enum.ApplyStrokeMode.Border
	made.Parent = round
end

-- A sign that points up, of two bars, turned by so many degrees.
local function addArrow(parent, size, position, turned)
	local arrow = Instance.new("Frame")
	arrow.Name = "Arrow"
	arrow.AnchorPoint = Vector2.new(0.5, 0.5)
	arrow.BackgroundTransparency = 1
	arrow.Size = UDim2.fromScale(size, size)
	arrow.Position = position
	arrow.Rotation = turned
	for _, side in { -1, 1 } do
		local bar = Instance.new("Frame")
		bar.Name = "Bar"
		bar.AnchorPoint = Vector2.new(0.5, 0.5)
		bar.BackgroundColor3 = WHITE
		bar.BackgroundTransparency = 0.15
		bar.BorderSizePixel = 0
		bar.Size = UDim2.fromScale(0.72, 0.16)
		bar.Position = UDim2.fromScale(0.5 + side * 0.23, 0.5)
		bar.Rotation = side * 45
		bar.Parent = arrow
	end
	arrow.Parent = parent
end

-- Arrows at the four sides of the pad of the older modes.
local function addArrows(pad)
	for index = 0, 3 do
		local angle = index * math.pi / 2
		local at = UDim2.fromScale(0.5 + 0.38 * math.sin(angle), 0.5 - 0.38 * math.cos(angle))
		addArrow(pad, 0.2, at, index * 90)
	end
end

-- The thumbstick that comes up under a thumb shows where it will be only until it is used.
local function letGo()
	walkTouch = nil
	thumb = Vector3.zero
	if base then
		if trail.Visible then
			base.Visible = false
		end
		trail.Visible = false
		knob.Position = UDim2.fromScale(0.5, 0.5)
	end
end

-- Shows the knob under the finger, and dots from where it came down.
local function drawTrail(from, reach)
	local scale = reach / (STICK * REACH)
	local start = centre - controls.AbsolutePosition
	trail.Position = UDim2.fromOffset(start.X, start.Y)
	trail.Knob.Position = UDim2.fromOffset(from.X, from.Y)
	local free = from.Magnitude - KNOB / 2 * scale
	for index, dot in dots do
		local along = (index - 1) * DOT_APART * scale
		dot.Visible = along < free
		if dot.Visible then
			local at = from.Unit * along
			dot.Position = UDim2.fromOffset(at.X, at.Y)
		end
	end
end

local function follow(at)
	local from = Vector2.new(at.X, at.Y) - centre
	local reach = base.AbsoluteSize.X * REACH
	local pushed = math.min(from.Magnitude / reach, 1)
	if touchMode == "DynamicThumbstick" then
		drawTrail(from, reach)
	end
	if pushed < 0.05 then
		thumb = Vector3.zero
		knob.Position = UDim2.fromScale(0.5, 0.5)
		return
	end
	local way = from.Unit
	if touchMode == "DPad" then
		-- Eight ways, and a full stride in each.
		local angle = math.round(math.atan2(way.Y, way.X) / (math.pi / 4)) * (math.pi / 4)
		way = Vector2.new(math.cos(angle), math.sin(angle))
		pushed = if pushed < 0.25 then 0 else 1
	end
	thumb = Vector3.new(way.X, 0, way.Y) * pushed
	knob.Position = UDim2.fromScale(0.5 + way.X * pushed * REACH, 0.5 + way.Y * pushed * REACH)
end

-- The sign on the jump button: a broad arrow up, over a line. The head is the upper half
-- of a square stood on its corner. Places and sizes are shares of the button's.
local function addJumpSign(button)
	local function box(name, y, width, height)
		local made = Instance.new("Frame")
		made.Name = name
		made.AnchorPoint = Vector2.new(0.5, 0)
		made.Position = UDim2.fromScale(0.5, y)
		made.Size = UDim2.fromScale(width, height)
		made.BackgroundColor3 = WHITE
		made.BackgroundTransparency = 0.4
		made.BorderSizePixel = 0
		made.Parent = button
		return made
	end
	local head = box("Head", 0.33, 0.34, 0.2)
	head.BackgroundTransparency = 1
	head.ClipsDescendants = true
	local square = Instance.new("Frame")
	square.Name = "Square"
	square.AnchorPoint = Vector2.new(0.5, 0.5)
	square.Position = UDim2.fromScale(0.5, 0.9)
	square.Size = UDim2.fromScale(0.72, 0.72)
	square.SizeConstraint = Enum.SizeConstraint.RelativeXX
	square.BackgroundColor3 = WHITE
	square.BackgroundTransparency = 0.4
	square.BorderSizePixel = 0
	square.Rotation = 45
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0.08, 0)
	corner.Parent = square
	square.Parent = head
	box("Stem", 0.53, 0.13, 0.09)
	box("Line", 0.635, 0.13, 0.015)
end

local function makeTouchControls(mode)
	if touchGui then
		touchGui:Destroy()
	end
	touchMode = mode
	touchGui = Instance.new("ScreenGui")
	touchGui.Name = "TouchGui"
	touchGui.ResetOnSpawn = false
	touchGui.DisplayOrder = -10
	controls = Instance.new("Frame")
	controls.Name = "TouchControlFrame"
	controls.BackgroundTransparency = 1
	controls.Size = UDim2.fromScale(1, 1)
	controls.Parent = touchGui

	local camera = workspace.CurrentCamera
	local screen = camera and camera.ViewportSize or Vector2.new(1280, 720)
	local small = math.min(screen.X, screen.Y) <= SMALL_SCREEN
	local scale = if small then 1 else 2

	local walks = mode ~= "ClickToMove" and mode ~= "Scriptable"
	area = Instance.new("Frame")
	area.Name = "WalkArea"
	area.BackgroundTransparency = 1
	area.AnchorPoint = Vector2.new(0, 1)
	area.Position = UDim2.fromScale(0, 1)
	area.Size = WALK_AREA
	area.Active = true
	area.Visible = walks
	area.Parent = controls
	local wide = (if mode == "DPad" or mode == "Thumbpad" then STICK * 1.4 else STICK) * scale
	base = disc("Frame", "Thumbstick", controls, wide, BLACK, 1)
	base.Position = UDim2.new(0, STICK_AT.X * scale, 1, -STICK_AT.Y * scale)
	base.Visible = walks
	local ground = disc("Frame", "Ground", base, wide - 9 * scale, BLACK, 0.5)
	ring(ground, 0, 2.5 * scale, BLACK, 0.75)
	ring(ground, 2.5 * scale, 2 * scale, BLACK, 0.5)
	knob = disc("Frame", "Knob", base, 29 * scale, WHITE, 0.5)
	ring(knob, 0, 1.5 * scale, BLACK, 0.7)
	ring(knob, 1.5 * scale, 1 * scale, WHITE, 0.7)
	knob.Visible = mode ~= "DPad"
	if mode == "DPad" or mode == "Thumbpad" then
		addArrows(base)
	end

	trail = Instance.new("Frame")
	trail.Name = "Trail"
	trail.BackgroundTransparency = 1
	trail.Size = UDim2.fromOffset(0, 0)
	trail.Visible = false
	trail.Parent = controls
	for index = 1, DOTS do
		local dot = disc("Frame", "Dot", trail, (if index == 1 then 3 else DOT) * scale, WHITE, 0.8 - index * 0.05)
		ring(dot, 0, 0.6 * scale, BLACK, 0.9)
		dots[index] = dot
	end
	local held = disc("Frame", "Knob", trail, (KNOB - 6) * scale, BLACK, 0.6)
	ring(held, 0, 2 * scale, BLACK, 0.8)
	ring(held, 2 * scale, 1 * scale, BLACK, 0.6)

	local size, at = JUMP_LARGE, JUMP_LARGE_AT
	if small then
		size, at = JUMP_SMALL, JUMP_SMALL_AT
	end
	jumpButton = disc("ImageButton", "JumpButton", controls, size, BLACK, 1)
	jumpButton.AutoButtonColor = false
	jumpButton.Selectable = false
	jumpButton.Position = UDim2.new(1, size / 2 - at.X, 1, size / 2 - at.Y)
	jumpButton.Visible = mode ~= "Scriptable"
	local face = disc("Frame", "Face", jumpButton, size * 0.874, BLACK, 0.5)
	ring(face, 0, size * 0.04, WHITE, 0.8)
	ring(face, size * 0.04, size * 0.023, BLACK, 0.5)
	addJumpSign(jumpButton)

	area.InputBegan:Connect(function(input)
		if input.UserInputType ~= Enum.UserInputType.Touch or walkTouch then
			return
		end
		local at = Vector2.new(input.Position.X, input.Position.Y)
		walkTouch = input
		if touchMode == "DynamicThumbstick" then
			centre = at
			base.Visible = false
			trail.Visible = true
			drawTrail(Vector2.zero, base.AbsoluteSize.X * REACH)
		else
			centre = base.AbsolutePosition + base.AbsoluteSize / 2
			follow(at)
		end
	end)
	jumpButton.InputBegan:Connect(function(input)
		if input.UserInputType == Enum.UserInputType.Touch then
			jumpTouch = input
		end
	end)
	letGo()
	jumpTouch = nil
	touchGui.Parent = player:WaitForChild("PlayerGui")
end

UserInputService.TouchMoved:Connect(function(input)
	if input == walkTouch then
		follow(input.Position)
	end
end)
UserInputService.TouchEnded:Connect(function(input)
	if input == walkTouch then
		letGo()
	elseif input == jumpTouch then
		jumpTouch = nil
	end
end)

-- ----- Modes -----

local function usesTouch()
	return UserInputService.PreferredInput == Enum.PreferredInput.Touch
end

-- The mode the place names, or else the one the player chose.
local function mode()
	if usesTouch() then
		local wanted = player.DevTouchMovementMode.Name
		if wanted == "UserChoice" then
			wanted = settings.TouchMovementMode.Name
		end
		return if wanted == "Default" then "DynamicThumbstick" else wanted
	end
	local wanted = player.DevComputerMovementMode.Name
	if wanted == "UserChoice" then
		wanted = settings.ComputerMovementMode.Name
	end
	return if wanted == "Default" then "KeyboardMouse" else wanted
end

local function showTouchControls(now)
	local shown = usesTouch()
		and module:IsEnabled()
		and GuiService.TouchControlsEnabled
		and not UserInputService.ModalEnabled
		and humanoid ~= nil
	if shown and now ~= touchMode then
		makeTouchControls(now)
	end
	if touchGui and touchGui.Enabled ~= shown then
		touchGui.Enabled = shown
		letGo()
		jumpTouch = nil
	end
end

-- ----- Walking to a click -----

local function endWalk()
	if walk and walk.blocked then
		walk.blocked:Disconnect()
	end
	walk = nil
	nearest, stuck = math.huge, 0
end

-- Goes for the next point of the way, jumping if that is how it is come to.
local function goOn(way)
	way.next += 1
	nearest, stuck = math.huge, 0
	local point = way.points[way.next]
	if point and point.Action == Enum.PathWaypointAction.Jump then
		humanoid.Jump = true
	end
end

-- Finds the way to a place, and gives up if there is none.
local function findWay(goal, tries)
	local root = humanoid and humanoid.RootPart
	if not root or tries > MOST_TRIES then
		endWalk()
		return
	end
	local way = { goal = goal, tries = tries, next = 1 }
	endWalk()
	walk = way
	local path = PathfindingService:CreatePath({ WaypointSpacing = math.huge })
	local computed = pcall(path.ComputeAsync, path, root.Position, goal)
	if walk ~= way then
		return
	end
	if not computed or path.Status ~= Enum.PathStatus.Success or not humanoid then
		endWalk()
		return
	end
	way.points = path:GetWaypoints()
	-- What comes in the way behind the character does not matter.
	way.blocked = path.Blocked:Connect(function(index)
		if walk == way and index >= way.next then
			findWay(goal, tries + 1)
		end
	end)
	goOn(way)
end

local function onPlace(position)
	local camera = workspace.CurrentCamera
	if not humanoid or not camera or mode() ~= "ClickToMove" then
		return
	end
	local ray = camera:ScreenPointToRay(position.X, position.Y)
	local params = RaycastParams.new()
	params.FilterDescendantsInstances = { player.Character }
	local hit = workspace:Raycast(ray.Origin, ray.Direction * CLICK_REACH, params)
	if hit then
		findWay(hit.Position, 1)
	else
		endWalk()
	end
end

UserInputService.TouchTapInWorld:Connect(function(position, processed)
	if not processed then
		onPlace(position)
	end
end)
UserInputService.InputBegan:Connect(function(input, processed)
	if not processed and input.UserInputType == Enum.UserInputType.MouseButton1 then
		onPlace(input.Position)
	end
end)

-- Whether a jump gets the character on: over what is at its feet but not at its head.
local function shouldJump(root, way)
	local params = RaycastParams.new()
	params.FilterDescendantsInstances = { player.Character }
	params.RespectCanCollide = true
	local half = root.Size.Y / 2
	local feet = root.Position - Vector3.new(0, half + humanoid.HipHeight - 0.6, 0)
	local ahead = way * LOOK_AHEAD
	if not workspace:Raycast(feet, ahead, params) then
		return false
	end
	local over = feet + Vector3.new(0, humanoid.JumpHeight, 0)
	return workspace:Raycast(over, ahead, params) == nil
end

-- The way to the next point. The character stands while its way is looked for.
local function followWay(root, dt)
	local way = walk
	while way.points do
		local point = way.points[way.next]
		if not point then
			endWalk()
			break
		end
		local flat = Vector3.new(1, 0, 1)
		local on = (point.Position - root.Position) * flat
		local along = (point.Position - way.points[way.next - 1].Position) * flat
		local left = on.Magnitude
		-- One that was run past is reached too.
		if left > REACHED and on:Dot(along) > 0 then
			stuck = if left < nearest - 0.1 then 0 else stuck + dt
			nearest = math.min(nearest, left)
			if stuck > GIVE_UP then
				task.spawn(findWay, way.goal, way.tries + 1)
				break
			end
			return on.Unit
		end
		goOn(way)
	end
	return Vector3.zero
end

-- ----- Each frame -----

local function onCharacter(character)
	humanoid = nil
	steering = false
	endWalk()
	local found = character:WaitForChild("Humanoid", 10)
	if found and player.Character == character then
		humanoid = found
	end
end

local function update(dt)
	local now = mode()
	showTouchControls(now)
	if not humanoid or humanoid.Parent == nil then
		return
	end
	-- A place that sets the movement mode to Scriptable moves the character itself, and
	-- so does one that turned the controls off.
	if now == "Scriptable" or not module:IsEnabled() or humanoid.Health <= 0 then
		endWalk()
		module:Tell(Vector3.zero)
		if steering then
			steering = false
			humanoid:Move(Vector3.zero, false)
		end
		return
	end
	steering = true
	local way = Vector3.zero
	if now ~= "ClickToMove" or usesTouch() then
		way = Vector3.new(keys.right - keys.left, 0, keys.back - keys.forward)
	end
	way += stick + thumb
	module:Tell(way)
	local root = humanoid.RootPart
	local seat = humanoid.SeatPart
	if seat and seat:IsA("VehicleSeat") then
		-- The throttle and the steering are the vehicle's own, wherever the camera looks.
		way += Vector3.new(0, 0, brake - gas)
		module:Tell(way)
		humanoid:Move(seat.CFrame:VectorToWorldSpace(way), false)
	elseif way.Magnitude > 0 or not walk or not root then
		if way.Magnitude > 0 then
			endWalk()
		end
		-- Relative to the camera: -Z is the way it faces along the ground.
		humanoid:Move(way, true)
	else
		humanoid:Move(followWay(root, dt), false)
	end
	if next(jumpKeys) or jumpTouch then
		humanoid.Jump = true
	elseif usesTouch() and thumb.Magnitude > 0 and root and humanoid.AutoJumpEnabled then
		local moving = humanoid.MoveDirection
		if moving.Magnitude > 0 and shouldJump(root, moving.Unit) then
			humanoid.Jump = true
		end
	end
end

bindDevices()
UserInputService.TextBoxFocused:Connect(forget)
RunService:BindToRenderStep("DefaultControl", RENDER_PRIORITY, update)
player.CharacterAdded:Connect(onCharacter)
if player.Character then
	onCharacter(player.Character)
end
