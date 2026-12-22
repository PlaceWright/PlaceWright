-- The default camera script: a camera that follows the local player's character and
-- turns round it. Original work, written against the engine's own script API.
--
-- Hold the right mouse button and move the mouse to turn it; the left and right
-- arrows turn it too. The wheel, or I and O, zoom. Zoomed all the way in it is first
-- person: the mouse is held, turns the view, and the character is not drawn. Shift
-- holds the mouse the same way from behind the shoulder, where the place allows it.
--
-- It runs while the camera's CameraType is Custom and leaves the camera alone
-- otherwise.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer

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
-- The character is not drawn while the camera is nearer to it than this.
local HIDE_BELOW = 1.5
-- The point followed on a character: this far above the middle of its root part.
local HEAD_HEIGHT = 1.5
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
local turn = Vector2.zero -- mouse movement not yet applied, in pixels
local rightHeld = false
local mouseLock = false
local behaviour = nil -- the MouseBehavior last asked for
local lockIcon = false -- whether the mouse lock pointer is asked for
local hidden = nil -- the character that is not drawn, if one is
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

-- The point to follow, and what a ray from it must pass through.
local function subjectPoint(camera)
	local subject = camera.CameraSubject
	if not subject then
		return nil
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
		return root.CFrame * (Vector3.new(0, HEAD_HEIGHT, 0) + offset), character, subject, root
	elseif subject:IsA("BasePart") then
		return subject.Position, subject
	end
	return nil
end

local function setModifier(character, modifier)
	if not character or character.Parent == nil then
		return
	end
	for _, part in character:GetDescendants() do
		if part:IsA("BasePart") then
			part.LocalTransparencyModifier = modifier
		end
	end
end

local function setHidden(character)
	if hidden == character then
		return
	end
	setModifier(hidden, 0)
	setModifier(character, 1)
	hidden = character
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

local function update(dt)
	local camera = workspace.CurrentCamera
	if not camera or camera.CameraType ~= Enum.CameraType.Custom then
		turn = Vector2.zero
		setBehaviour(Enum.MouseBehavior.Default)
		setLockIcon(false)
		setHidden(nil)
		setFacing(nil)
		followed = nil
		return
	end

	local nearest, farthest = zoomLimits()
	wanted = math.clamp(wanted, nearest, farthest)
	local firstPerson = wanted < FIRST_PERSON_BELOW
	local lockOn = mouseLock and player.DevEnableMouseLock ~= false
	local locked = firstPerson or lockOn
	setLockIcon(lockOn)
	if locked then
		setBehaviour(Enum.MouseBehavior.LockCenter)
	elseif rightHeld then
		setBehaviour(Enum.MouseBehavior.LockCurrentPosition)
	else
		setBehaviour(Enum.MouseBehavior.Default)
	end

	-- Turning: the mouse to the right turns the view to the right, down looks down.
	local sensitivity = UserInputService.MouseDeltaSensitivity or 1
	yaw -= turn.X * TURN_PER_PIXEL * sensitivity
	pitch -= turn.Y * TURN_PER_PIXEL * sensitivity
	turn = Vector2.zero
	local typing = UserInputService:GetFocusedTextBox() ~= nil
	if not typing and UserInputService:IsKeyDown(Enum.KeyCode.Left) then
		yaw += KEY_TURN_RATE * dt
	end
	if not typing and UserInputService:IsKeyDown(Enum.KeyCode.Right) then
		yaw -= KEY_TURN_RATE * dt
	end
	pitch = math.clamp(pitch, -PITCH_LIMIT, PITCH_LIMIT)

	local point, ignore, humanoid, root = subjectPoint(camera)
	if not point then
		followed = nil
		return
	end
	if not followed or (point - followed).Magnitude > SNAP_DISTANCE then
		followed = point
	else
		followed = followed:Lerp(point, 1 - math.exp(-FOLLOW_RATE * dt))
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
	-- once; it moves back out smoothly.
	local away = -rotation.LookVector
	local free = zoom
	if player.DevCameraOcclusionMode ~= Enum.DevCameraOcclusionMode.Invisicam then
		rayParams.FilterDescendantsInstances = { ignore }
		local hit = workspace:Raycast(origin, away * (zoom + RAY_REACH), rayParams)
		if hit then
			-- Far enough along the ray to stand CLEARANCE off the surface.
			local slant = math.max(math.abs(away:Dot(hit.Normal)), 0.05)
			free = math.clamp(hit.Distance - CLEARANCE / slant, NEAREST, zoom)
		end
	end
	if free < clear then
		clear = free
	else
		clear += (free - clear) * closing
	end
	local distance = math.min(zoom, clear)

	camera.CFrame = CFrame.new(origin) * rotation * CFrame.new(0, 0, distance)
	camera.Focus = CFrame.new(origin)

	local isCharacter = humanoid ~= nil
	setHidden(if isCharacter and (firstPerson or distance < HIDE_BELOW) then ignore else nil)
	-- A swimmer lies along the way it swims, whichever way the camera looks.
	local swims = isCharacter and humanoid:GetState() == Enum.HumanoidStateType.Swimming
	if isCharacter and locked and not swims then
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
	hidden = nil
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
			turn += Vector2.new(input.Delta.X, input.Delta.Y)
		end
	elseif input.UserInputType == Enum.UserInputType.MouseWheel and not processed then
		zoomBy(input.Position.Z)
	end
end)

-- The local player's camera follows its character unless a script says otherwise.
local camera = workspace.CurrentCamera
if camera then
	camera.CameraType = Enum.CameraType.Custom
end

RunService:BindToRenderStep("DefaultCamera", RENDER_PRIORITY, update)
player.CharacterAdded:Connect(onCharacter)
if player.Character then
	onCharacter(player.Character)
end
