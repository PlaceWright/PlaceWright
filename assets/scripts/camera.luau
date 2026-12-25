-- The default camera script: a camera that follows the local player's character and
-- turns round it. Original work, written against the engine's own script API.
--
-- Hold the right mouse button and move the mouse to turn it; the left and right arrows,
-- the right stick of a gamepad, a finger or two on a trackpad turn it too. The wheel, I
-- and O, a pinch, or a press of the right stick zoom. Zoomed all the way in it is first
-- person: the mouse is held, turns the view, and the character is not drawn. Shift
-- holds the mouse the same way from behind the shoulder, where the place allows it.
--
-- What it does follows the camera's CameraType, and for Custom the camera mode of the
-- player. It leaves the camera alone while the type is Fixed or Scriptable.

local ContextActionService = game:GetService("ContextActionService")
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer
local settings = UserSettings():GetService("UserGameSettings")

-- Every number here is a choice for the feel pass to tune.

-- Where in a frame the camera moves: after the controls are read.
local RENDER_PRIORITY = 200
-- How far behind the subject the camera starts, in studs, and how far down it looks.
local START_DISTANCE = 12.5
local START_PITCH = math.rad(-15)
-- How far up or down it may look.
local PITCH_LIMIT = math.rad(80)
-- The turn for each pixel the mouse moves, and for each second an arrow is held.
local TURN_PER_PIXEL = math.rad(0.4)
local KEY_TURN_RATE = math.rad(120)
-- The same for a finger, for two on a trackpad, and for a stick pushed all the way.
local TURN_PER_TOUCH = math.rad(0.35)
local TURN_PER_PAN = math.rad(0.3)
local STICK_TURN_RATE = Vector2.new(math.rad(200), math.rad(120))
-- A stick pushed less than this turns nothing.
local DEAD_ZONE = 0.15
-- The distances that a press of the right stick goes through.
local STICK_ZOOMS = { 0.5, 10, 20 }
-- How long after the player turned the camera it turns by itself again, in seconds, and
-- how quickly it comes round behind a vehicle.
local HANDS_OFF = 1
local VEHICLE_RATE = 2
local VEHICLE_SPEED = 4
-- One notch of the wheel changes the distance by this share, and by a stud at least.
local ZOOM_RATIO = 1.25
local ZOOM_MIN_STEP = 1
-- How quickly the distance and the followed point close on where they are going:
-- the share of the gap closed each second is 1 - exp(-rate).
local ZOOM_RATE = 12
local FOLLOW_RATE = 60
-- A subject that moves further than this in one frame is not followed but jumped to.
local SNAP_DISTANCE = 20
-- A wanted distance under this is first person.
local FIRST_PERSON_BELOW = 1
-- The character fades from the first of these distances on, and is not drawn within the
-- second.
local FADE_BELOW = 2.5
local HIDE_BELOW = 1.5
-- How see-through Invisicam makes what is in the way.
local INVISICAM = 0.75
-- A part this see-through does not push the camera in.
local CLEAR_PART = 0.95
-- The point followed on a character: this far above the middle of its root part.
local HEAD_HEIGHT = 1.5
-- And the same above a vehicle's seat.
local VEHICLE_HEIGHT = 4
-- How far to the right the camera sits while Shift holds the mouse.
local SHOULDER_OFFSET = 1.75
-- The pointer shown while mouse lock is on.
local MOUSE_LOCK_ICON = "placewright://cursors/mouse-lock"
-- The camera keeps this far from a surface behind it, and never comes nearer to the
-- followed point than NEAREST because of one.
local CLEARANCE = 0.7
local NEAREST = 0.5
-- How far past the camera the ray looks for a surface.
local RAY_REACH = 2

local yaw = 0
local pitch = START_PITCH
local wanted = START_DISTANCE -- the distance asked for
local zoom = START_DISTANCE -- the distance as it closes on `wanted`
local clear = START_DISTANCE -- how far the camera may be before something is in the way
local followed = nil -- the point the camera turns round
local turn = Vector2.zero -- how far to turn that is not yet applied, in radians
local stick = Vector2.zero -- where the right stick is
local touches = {} -- the fingers on the world, and where each is
local pinched = nil -- how far apart two of them were
local handsOff = HANDS_OFF -- seconds since the player turned the camera
local toggled = false -- whether the right button switched turning on
local lastType = nil -- the CameraType of the last frame
local kept = nil -- where the camera is from what it is fixed to, for Attach and Track
local faded = {} -- what Invisicam made see-through
local rightHeld = false
local mouseLock = false
local behaviour = nil -- the MouseBehavior last asked for
local lockIcon = false -- whether the mouse lock pointer is asked for
local hidden = nil -- the character that is not drawn whole, if one is
local facing = nil -- the Humanoid that is turned with the camera, if one is

local rayParams = RaycastParams.new()

local function zoomLimits()
	if player.CameraMode == Enum.CameraMode.LockFirstPerson then
		return NEAREST, NEAREST
	end
	local nearest = math.max(player.CameraMinZoomDistance or NEAREST, NEAREST)
	local farthest = math.max(player.CameraMaxZoomDistance or 400, nearest)
	return nearest, farthest
end

local function zoomBy(notches)
	local nearest, farthest = zoomLimits()
	local step = math.max(wanted * (ZOOM_RATIO - 1), ZOOM_MIN_STEP) * notches
	local distance = wanted - step
	if distance < FIRST_PERSON_BELOW and notches > 0 then
		distance = nearest
	end
	wanted = math.clamp(distance, nearest, farthest)
end

local function zoomTo(factor)
	local nearest, farthest = zoomLimits()
	local distance = math.max(wanted, NEAREST) * factor
	if wanted < FIRST_PERSON_BELOW and factor > 1 then
		distance = math.max(distance, FIRST_PERSON_BELOW)
	elseif distance < FIRST_PERSON_BELOW then
		distance = nearest
	end
	wanted = math.clamp(distance, nearest, farthest)
end

-- The next distance of the gamepad's, and the nearest after the farthest.
local function zoomOn()
	local nearest, farthest = zoomLimits()
	for _, distance in STICK_ZOOMS do
		if distance > wanted + 0.5 and distance <= farthest then
			wanted = math.max(distance, nearest)
			return
		end
	end
	wanted = math.clamp(STICK_ZOOMS[1], nearest, farthest)
end

local function vehiclePoint(seat)
	return seat.Position + Vector3.new(0, VEHICLE_HEIGHT, 0)
end

-- The point to follow, what a ray from it must pass through, and what it is of: a
-- Humanoid and its root part, or the part alone. The last is a vehicle's seat.
local function subjectPoint(camera)
	local subject = camera.CameraSubject
	if not subject then
		return nil
	end
	if subject:IsA("Model") then
		local person = subject:FindFirstChildOfClass("Humanoid")
		if not person then
			local middle = subject:GetBoundingBox()
			return middle.Position, subject, nil, subject.PrimaryPart
		end
		subject = person
	end
	if subject:IsA("Humanoid") then
		local character = subject.Parent
		local root = character and character:FindFirstChild("HumanoidRootPart")
		if not root then
			return nil
		end
		if subject.Health <= 0 then
			-- A dead character has come apart: its head is followed as it drops,
			-- and what is left of it once the head is gone.
			local head = character:FindFirstChild("Head")
			local part = if head and head:IsA("BasePart") then head else root
			return part.Position, character, subject, root
		end
		local offset = subject.CameraOffset or Vector3.zero
		local seat = subject.SeatPart
		if seat and seat:IsA("VehicleSeat") then
			local vehicle = seat:FindFirstAncestorOfClass("Model") or seat
			return vehiclePoint(seat) + offset, { character, vehicle }, subject, root, seat
		end
		return root.CFrame * (Vector3.new(0, HEAD_HEIGHT, 0) + offset), character, subject, root
	elseif subject:IsA("VehicleSeat") then
		local vehicle = subject:FindFirstAncestorOfClass("Model") or subject
		return vehiclePoint(subject), vehicle, nil, subject, subject
	elseif subject:IsA("BasePart") then
		return subject.Position, subject, nil, subject
	elseif subject:IsA("Attachment") then
		return subject.WorldPosition, subject.Parent, nil, nil
	end
	return nil
end

-- A character's parts, what it wears and the images on them. What the hand holds is seen
-- in first person too.
local function setModifier(character, modifier)
	if not character or character.Parent == nil then
		return
	end
	for _, part in character:GetDescendants() do
		local drawn = part:IsA("BasePart") or part:IsA("Decal")
		if drawn and not part:FindFirstAncestorOfClass("Tool") then
			part.LocalTransparencyModifier = modifier
		end
	end
end

local function setHidden(character, modifier)
	if hidden and hidden ~= character then
		setModifier(hidden, 0)
	end
	-- Each frame, as what it wears may have changed.
	if character then
		setModifier(character, modifier)
	end
	hidden = character
end

-- Makes these parts see-through, and those that no longer are among them as they were.
local function setFaded(parts)
	local now = {}
	for _, part in parts do
		now[part] = true
		if not faded[part] then
			part.LocalTransparencyModifier = INVISICAM
		end
	end
	for part in faded do
		if not now[part] then
			part.LocalTransparencyModifier = 0
		end
	end
	faded = now
end

-- Turns the character the way the camera faces while the mouse is held, as it is in
-- first person, and gives the turning back to the Humanoid afterwards.
local function setFacing(humanoid, root)
	if facing ~= humanoid then
		if facing and facing.Parent then
			facing.AutoRotate = true
		end
		facing = humanoid
		if humanoid then
			humanoid.AutoRotate = false
		end
	end
	if humanoid and root then
		local look = root.CFrame.LookVector
		local current = math.atan2(-look.X, -look.Z)
		local difference = (yaw - current + math.pi) % (2 * math.pi) - math.pi
		if math.abs(difference) > 0.001 then
			root.CFrame = CFrame.new(root.Position) * CFrame.Angles(0, yaw, 0)
		end
	end
end

local function setBehaviour(wantedBehaviour)
	if behaviour ~= wantedBehaviour then
		behaviour = wantedBehaviour
		UserInputService.MouseBehavior = wantedBehaviour
	end
end

local function setLockIcon(shown)
	if lockIcon ~= shown then
		lockIcon = shown
		UserInputService.MouseIcon = if shown then MOUSE_LOCK_ICON else ""
	end
end

-- Gives back the mouse, the character and what else the camera took.
local function letGo()
	turn = Vector2.zero
	setBehaviour(Enum.MouseBehavior.Default)
	setLockIcon(false)
	setHidden(nil)
	setFaded({})
	setFacing(nil)
	followed = nil
end

-- How the camera goes about its subject: Classic, Follow, Orbital or CameraToggle.
local function movementMode(camera)
	if camera.CameraType ~= Enum.CameraType.Custom then
		return camera.CameraType.Name
	end
	local touch = UserInputService.PreferredInput == Enum.PreferredInput.Touch
	local wanted = if touch then player.DevTouchCameraMode.Name else player.DevComputerCameraMode.Name
	if wanted == "UserChoice" then
		wanted = if touch
			then settings.TouchCameraMovementMode.Name
			else settings.ComputerCameraMovementMode.Name
	end
	if wanted == "Default" then
		return if touch then "Follow" else "Classic"
	end
	return wanted
end

-- The types that hold the camera to its subject and that the player does not turn.
local function hold(camera, point, root)
	local kind = camera.CameraType
	local fresh = kind ~= lastType or not kept
	if kind == Enum.CameraType.Watch then
		kept = true
		if (point - camera.CFrame.Position).Magnitude > 0.01 then
			camera.CFrame = CFrame.lookAt(camera.CFrame.Position, point)
		end
	elseif kind == Enum.CameraType.Track then
		if fresh then
			kept = camera.CFrame - point
		end
		camera.CFrame = kept + point
	else
		local frame = CFrame.new(point) * (if root then root.CFrame.Rotation else CFrame.identity)
		if fresh then
			kept = frame:ToObjectSpace(camera.CFrame)
		end
		camera.CFrame = frame * kept
	end
	camera.Focus = CFrame.new(point)
end

-- What the player asked to turn since the last frame.
local function readTurn(dt)
	local asked = turn
	turn = Vector2.zero
	if not UserInputService:GetFocusedTextBox() then
		if UserInputService:IsKeyDown(Enum.KeyCode.Left) then
			asked -= Vector2.new(KEY_TURN_RATE * dt, 0)
		end
		if UserInputService:IsKeyDown(Enum.KeyCode.Right) then
			asked += Vector2.new(KEY_TURN_RATE * dt, 0)
		end
	end
	asked += stick * STICK_TURN_RATE * (settings.GamepadCameraSensitivity * dt)
	handsOff = if asked.Magnitude > 0 then 0 else handsOff + dt
	return asked
end

-- How far the camera turns by itself to come behind what it follows.
local function turnBehind(mode, moved, root, vehicle, dt)
	if handsOff < HANDS_OFF then
		return 0
	end
	if vehicle then
		local speed = vehicle.AssemblyLinearVelocity
		local look = vehicle.CFrame.LookVector
		if math.abs(speed:Dot(look)) < VEHICLE_SPEED then
			return 0
		end
		-- It looks the way the vehicle goes, back as well as forward.
		look *= math.sign(speed:Dot(look))
		local difference = (math.atan2(-look.X, -look.Z) - yaw + math.pi) % (2 * math.pi) - math.pi
		return difference * (1 - math.exp(-VEHICLE_RATE * dt))
	elseif mode == "Follow" and root then
		-- As if on a rope: what goes sideways draws it round.
		local aside = moved:Dot(CFrame.Angles(0, yaw, 0).RightVector)
		return -aside / math.max(zoom, 5)
	end
	return 0
end

-- How far behind the point the camera may be before something is in the way.
local function room(origin, away, ignore)
	local passed = if typeof(ignore) == "table" then table.clone(ignore) else { ignore }
	for _ = 1, 8 do
		rayParams.FilterDescendantsInstances = passed
		local hit = workspace:Raycast(origin, away * (zoom + RAY_REACH), rayParams)
		if not hit then
			break
		elseif hit.Instance.Transparency < CLEAR_PART then
			-- Far enough along the ray to stand CLEARANCE off the surface.
			local slant = math.max(math.abs(away:Dot(hit.Normal)), 0.05)
			return math.clamp(hit.Distance - CLEARANCE / slant, NEAREST, zoom)
		end
		table.insert(passed, hit.Instance)
	end
	return zoom
end

local function update(dt)
	local camera = workspace.CurrentCamera
	local kind = camera and camera.CameraType
	if not camera or kind == Enum.CameraType.Fixed or kind == Enum.CameraType.Scriptable then
		letGo()
		lastType, kept = kind, nil
		return
	end
	local point, ignore, humanoid, root, vehicle = subjectPoint(camera)
	if kind == Enum.CameraType.Attach or kind == Enum.CameraType.Watch or kind == Enum.CameraType.Track then
		letGo()
		if point then
			hold(camera, point, root)
		end
		lastType = kind
		return
	end
	lastType, kept = kind, nil

	local mode = movementMode(camera)
	local nearest, farthest = zoomLimits()
	wanted = math.clamp(wanted, nearest, farthest)
	local firstPerson = wanted < FIRST_PERSON_BELOW
	local lockOn = mouseLock and player.DevEnableMouseLock ~= false
	local locked = firstPerson or lockOn
	setLockIcon(lockOn)
	if locked or (mode == "CameraToggle" and toggled) then
		setBehaviour(Enum.MouseBehavior.LockCenter)
	elseif rightHeld then
		setBehaviour(Enum.MouseBehavior.LockCurrentPosition)
	else
		setBehaviour(Enum.MouseBehavior.Default)
	end

	-- Turning: to the right turns the view to the right, down looks down.
	local asked = readTurn(dt)
	yaw -= asked.X
	if mode ~= "Orbital" then
		pitch = math.clamp(pitch - asked.Y, -PITCH_LIMIT, PITCH_LIMIT)
	end

	if not point then
		followed = nil
		return
	end
	if not followed or (point - followed).Magnitude > SNAP_DISTANCE then
		followed = point
	else
		local before = followed
		followed = followed:Lerp(point, 1 - math.exp(-FOLLOW_RATE * dt))
		if not locked then
			yaw += turnBehind(mode, followed - before, root, vehicle, dt)
		end
	end

	local closing = 1 - math.exp(-ZOOM_RATE * dt)
	zoom += (wanted - zoom) * closing

	local level = CFrame.Angles(0, yaw, 0)
	local rotation = level * CFrame.Angles(pitch, 0, 0)
	local origin = followed
	if locked and not firstPerson then
		origin += level.RightVector * SHOULDER_OFFSET
	end

	-- Whatever is between the followed point and the camera pulls the camera in at
	-- once, and it moves back out smoothly; or it is made see-through.
	local invisicam = player.DevCameraOcclusionMode == Enum.DevCameraOcclusionMode.Invisicam
	local free = if invisicam then zoom else room(origin, -rotation.LookVector, ignore)
	if free < clear then
		clear = free
	else
		clear += (free - clear) * closing
	end
	local distance = math.min(zoom, clear)

	camera.CFrame = CFrame.new(origin) * rotation * CFrame.new(0, 0, distance)
	camera.Focus = CFrame.new(origin)

	if invisicam and not firstPerson then
		local points = { origin }
		if root then
			table.insert(points, root.Position)
			table.insert(points, root.Position - Vector3.new(0, root.Size.Y, 0))
		end
		local skip = if typeof(ignore) == "table" then ignore else { ignore }
		setFaded(camera:GetPartsObscuringTarget(points, skip))
	else
		setFaded({})
	end
	local fade = math.clamp((FADE_BELOW - distance) / (FADE_BELOW - HIDE_BELOW), 0, 1)
	local character = humanoid and humanoid.Parent
	-- From inside a vehicle only first person hides who drives it.
	local fades = fade > 0 and (firstPerson or not vehicle)
	setHidden(if fades then character else nil, fade)
	-- A swimmer lies along the way it swims, whichever way the camera looks, and who sits
	-- faces as the seat does.
	local state = humanoid and humanoid:GetState()
	local upright = state ~= Enum.HumanoidStateType.Swimming and state ~= Enum.HumanoidStateType.Seated
	if humanoid and locked and upright then
		setFacing(humanoid, root)
	else
		setFacing(nil)
	end
end

local function onCharacter(character)
	local humanoid = character:WaitForChild("Humanoid", 10)
	local camera = workspace.CurrentCamera
	if not humanoid or not camera or player.Character ~= character then
		return
	end
	camera.CameraSubject = humanoid
	followed = nil
	setHidden(nil)
	facing = nil
	-- Every character is looked at from behind, at the angle the camera starts with.
	local root = character:FindFirstChild("HumanoidRootPart")
	if root then
		local look = root.CFrame.LookVector
		yaw = math.atan2(-look.X, -look.Z)
		pitch = START_PITCH
	end
end

UserInputService.InputBegan:Connect(function(input, processed)
	if processed then
		return
	end
	if input.UserInputType == Enum.UserInputType.MouseButton2 then
		rightHeld = true
		toggled = not toggled
	elseif input.KeyCode == Enum.KeyCode.LeftShift or input.KeyCode == Enum.KeyCode.RightShift then
		mouseLock = not mouseLock
	elseif input.KeyCode == Enum.KeyCode.I then
		zoomBy(1)
	elseif input.KeyCode == Enum.KeyCode.O then
		zoomBy(-1)
	end
end)

UserInputService.InputEnded:Connect(function(input)
	if input.UserInputType == Enum.UserInputType.MouseButton2 then
		rightHeld = false
	end
end)

UserInputService.InputChanged:Connect(function(input, processed)
	if input.UserInputType == Enum.UserInputType.MouseMovement then
		if rightHeld or behaviour == Enum.MouseBehavior.LockCenter then
			local by = Vector2.new(input.Delta.X, input.Delta.Y)
			turn += by * TURN_PER_PIXEL * settings.MouseSensitivity
		end
	elseif input.UserInputType == Enum.UserInputType.MouseWheel and not processed then
		zoomBy(input.Position.Z)
	end
end)

-- Two fingers on a trackpad: they turn it as they go, and a pinch zooms.
UserInputService.PointerAction:Connect(function(_, pan, pinch, processed)
	if not processed then
		turn += pan * TURN_PER_PAN
		if pinch ~= 0 then
			zoomTo(1 / math.max(1 + pinch, 0.1))
		end
	end
end)

-- Fingers that nothing of the interface took: one turns the camera, two pinch.
local function apart()
	local first, second = nil, nil
	for _, at in touches do
		if not first then
			first = at
		elseif not second then
			second = at
		else
			return nil
		end
	end
	return first and second and (first - second).Magnitude
end

-- Whether a finger takes hold of something that is dragged, and so does not turn the
-- camera.
local function takesHold(input)
	local camera = workspace.CurrentCamera
	if not camera then
		return false
	end
	local ray = camera:ScreenPointToRay(input.Position.X, input.Position.Y)
	local hit = workspace:Raycast(ray.Origin, ray.Direction * 1000)
	local at = hit and hit.Instance
	while at and at ~= workspace do
		local detector = at:FindFirstChildWhichIsA("ClickDetector")
		if detector then
			return detector:IsA("DragDetector") and detector.Enabled
		end
		at = at.Parent
	end
	return false
end

UserInputService.TouchStarted:Connect(function(input, processed)
	if not processed and not takesHold(input) then
		touches[input] = Vector2.new(input.Position.X, input.Position.Y)
		pinched = apart()
	end
end)

UserInputService.TouchMoved:Connect(function(input)
	if not touches[input] then
		return
	end
	touches[input] = Vector2.new(input.Position.X, input.Position.Y)
	local now = apart()
	if now and pinched then
		if now > 1 then
			zoomTo(pinched / now)
			pinched = now
		end
	else
		turn += Vector2.new(input.Delta.X, input.Delta.Y) * TURN_PER_TOUCH
	end
end)

UserInputService.TouchEnded:Connect(function(input)
	touches[input] = nil
	pinched = apart()
end)

local function bindGamepad()
	local priority = Enum.ContextActionPriority.Medium.Value
	ContextActionService:BindActionAtPriority("defaultlook", function(_, state, input)
		local at = Vector2.new(input.Position.X, -input.Position.Y)
		local pushed = math.min(at.Magnitude, 1)
		if state == Enum.UserInputState.Cancel or pushed < DEAD_ZONE then
			stick = Vector2.zero
		else
			-- Slow near the middle, for aiming, and full at the rim.
			local share = (pushed - DEAD_ZONE) / (1 - DEAD_ZONE)
			stick = at.Unit * share * share
		end
		return Enum.ContextActionResult.Pass
	end, false, priority, Enum.KeyCode.Thumbstick2)
	ContextActionService:BindActionAtPriority("defaultzoom", function(_, state)
		if state == Enum.UserInputState.Begin then
			zoomOn()
		end
		return Enum.ContextActionResult.Pass
	end, false, priority, Enum.KeyCode.ButtonR3)
end

-- The local player's camera follows its character unless a script says otherwise.
local camera = workspace.CurrentCamera
if camera then
	camera.CameraType = Enum.CameraType.Custom
end

rayParams.RespectCanCollide = true
bindGamepad()
RunService:BindToRenderStep("DefaultCamera", RENDER_PRIORITY, update)
player.CharacterAdded:Connect(onCharacter)
if player.Character then
	onCharacter(player.Character)
end
