-- The default animation script: plays idle, walk, jump, fall, climb, sit, or one of the
-- two swims on the character it is in, from what its Humanoid is doing, and holds its arm
-- out for a tool. A head that has a face wears the mood its description names. Original work, written against the
-- engine's own script API.

local character = script.Parent
local humanoid = character:WaitForChild("Humanoid")
local animator = humanoid:WaitForChild("Animator")

-- A character of six parts has the same clips made for its own joints.
local classic = humanoid.RigType == Enum.HumanoidRigType.R6
local CLIPS = "placewright://animations/" .. if classic then "classic/" else ""

-- The speed, in studs a second, at which the walk clip's feet do not slide.
local WALK_AUTHORED_SPEED = 16
-- Below this speed the character stands.
local MOVING_ABOVE = 0.5
-- The speed, in studs a second, at which the swim plays as it was made: one stroke
-- every second.
local SWIM_AUTHORED_SPEED = 11.5
-- Below this speed a swimmer treads water. One that floats up from the deep is faster,
-- and strokes slowly.
local SWIMMING_ABOVE = 2
-- The speed, in studs a second, at which the climb plays as it was made.
local CLIMB_AUTHORED_SPEED = 8
-- Seconds each change takes to fade.
local CLIMB_FADE = 0.15
local SIT_FADE = 0.2
local TOOL_FADE = 0.1
local SWIM_FADE = 0.3
local WALK_FADE = 0.15
local JUMP_FADE = 0.1
local FALL_FADE = 0.3
local LAND_FADE = 0.1
local DEATH_FADE = 0.2

-- The property of a HumanoidDescription that gives another animation for each.
local DESCRIBED = {
	idle = "IdleAnimation",
	walk = "WalkAnimation",
	jump = "JumpAnimation",
	fall = "FallAnimation",
	swim = "SwimAnimation",
	climb = "ClimbAnimation",
}

-- The priority is set here, not left to the clip, so that a developer's own clip
-- put in place of one of these layers as the original does.
local function load(name, priority)
	local animation = Instance.new("Animation")
	animation.Name = name
	-- A character that is dressed may move in a way of its own. What it wears is made
	-- for a body of fifteen parts.
	local description = humanoid:FindFirstChildOfClass("HumanoidDescription")
	local own = if description and not classic and DESCRIBED[name] then description[DESCRIBED[name]] else 0
	animation.AnimationId = if own ~= 0
		then "rbxassetid://" .. string.format("%d", own)
		else CLIPS .. name
	local track = animator:LoadAnimation(animation)
	track.Priority = priority
	return track
end

-- Idle is the lowest priority and plays all the time; the others play over it.
local idle, walk, jump, fall, swim, tread, climb
local function loadMoves()
	idle = load("idle", Enum.AnimationPriority.Idle)
	walk = load("walk", Enum.AnimationPriority.Movement)
	jump = load("jump", Enum.AnimationPriority.Action)
	fall = load("fall", Enum.AnimationPriority.Action)
	swim = load("swim", Enum.AnimationPriority.Movement)
	tread = load("swimidle", Enum.AnimationPriority.Movement)
	climb = load("climb", Enum.AnimationPriority.Movement)
end
loadMoves()
local sit = load("sit", Enum.AnimationPriority.Movement)
-- What the arm with a tool does goes over what the body does.
local holdTool = load("toolnone", Enum.AnimationPriority.Action)
-- A tool asks for one of these by a StringValue named toolanim that holds its name.
local toolMoves = {
	Slash = load("toolslash", Enum.AnimationPriority.Action2),
	Lunge = load("toollunge", Enum.AnimationPriority.Action2),
}

local speed = 0
local walking = false
local airborne = false
-- Which of the two swims plays, while the character swims.
local swimming = nil
-- Whether it climbs or sits, and the track that shows it.
local posture = nil
local dead = false

local function onGround()
	if dead or airborne or swimming or posture then
		return
	end
	if speed > MOVING_ABOVE then
		if not walking then
			walking = true
			walk:Play(WALK_FADE)
		end
		walk:AdjustSpeed(speed / WALK_AUTHORED_SPEED)
	elseif walking then
		walking = false
		walk:Stop(WALK_FADE)
	end
end

local function stopWalk()
	if walking then
		walking = false
		walk:Stop(WALK_FADE)
	end
end

local function leaveGround()
	airborne = true
	stopWalk()
end

local function land()
	if airborne then
		airborne = false
		jump:Stop(LAND_FADE)
		fall:Stop(LAND_FADE)
	end
end

local function inWater(swimSpeed)
	if dead then
		return
	end
	local track = if swimSpeed > SWIMMING_ABOVE then swim else tread
	if swimming ~= track then
		if swimming then
			swimming:Stop(SWIM_FADE)
		end
		swimming = track
		track:Play(SWIM_FADE)
	end
	if track == swim then
		swim:AdjustSpeed(swimSpeed / SWIM_AUTHORED_SPEED)
	end
end

local function leaveWater()
	if swimming then
		swimming:Stop(SWIM_FADE)
		swimming = nil
	end
end

local function setPosture(track, fade)
	if posture == track then
		return
	end
	if posture then
		posture:Stop(fade)
	end
	posture = track
	if track then
		stopWalk()
		track:Play(fade)
	end
end

local function onState(_, new)
	if dead then
		return
	end
	if new == Enum.HumanoidStateType.Climbing or new == Enum.HumanoidStateType.Seated then
		leaveWater()
		land()
		local climbs = new == Enum.HumanoidStateType.Climbing
		setPosture(if climbs then climb else sit, if climbs then CLIMB_FADE else SIT_FADE)
		return
	end
	setPosture(nil, CLIMB_FADE)
	if new == Enum.HumanoidStateType.Swimming then
		stopWalk()
		-- A jump out of the water is still in it for a moment, and goes on; it ends by
		-- itself.
		airborne = false
		fall:Stop(LAND_FADE)
		inWater(0)
		return
	end
	leaveWater()
	if new == Enum.HumanoidStateType.Jumping then
		leaveGround()
		jump:Play(JUMP_FADE)
	elseif new == Enum.HumanoidStateType.Freefall then
		leaveGround()
		-- A jump plays to its end and stops itself; the fall fades in under it.
		fall:Play(FALL_FADE)
	else
		land()
		onGround()
	end
end

humanoid.Running:Connect(function(newSpeed)
	speed = newSpeed
	onGround()
end)
humanoid.Swimming:Connect(function(newSpeed)
	if humanoid:GetState() == Enum.HumanoidStateType.Swimming then
		inWater(newSpeed)
	end
end)
humanoid.Climbing:Connect(function(newSpeed)
	climb:AdjustSpeed(newSpeed / CLIMB_AUTHORED_SPEED)
end)
humanoid.StateChanged:Connect(onState)

-- The tool in the hand, and what it asks the arm to do.
local held = nil

local function onToolMove(value)
	local track = value:IsA("StringValue") and value.Name == "toolanim" and toolMoves[value.Value]
	if track then
		track:Play(0.05)
	end
end

local function onHeld()
	local tool = character:FindFirstChildOfClass("Tool")
	if tool and not tool:FindFirstChild("Handle") then
		tool = nil
	end
	if tool == held or dead then
		return
	end
	if tool then
		if not held then
			holdTool:Play(TOOL_FADE)
		end
		local moves
		moves = tool.ChildAdded:Connect(function(child)
			if held == tool then
				onToolMove(child)
			else
				moves:Disconnect()
			end
		end)
	else
		holdTool:Stop(TOOL_FADE)
	end
	held = tool
end

character.ChildAdded:Connect(onHeld)
character.ChildRemoved:Connect(onHeld)
humanoid.Died:Connect(function()
	dead = true
	for _, track in { idle, walk, jump, fall, swim, tread, climb, sit, holdTool } do
		track:Stop(DEATH_FADE)
	end
end)

-- The moves its description names, as they were last loaded.
local function described()
	local description = humanoid:FindFirstChildOfClass("HumanoidDescription")
	local ids = {}
	for _, property in { "Idle", "Walk", "Jump", "Fall", "Swim", "Climb" } do
		table.insert(ids, if description then description[property .. "Animation"] else 0)
	end
	return table.concat(ids, " ")
end
local moves = described()

humanoid.ApplyDescriptionFinished:Connect(function()
	local now = described()
	if now == moves or dead then
		return
	end
	moves = now
	for _, track in { idle, walk, jump, fall, swim, tread, climb } do
		track:Stop(0)
	end
	walking, airborne, swimming, posture = false, false, nil, nil
	loadMoves()
	idle:Play(0)
	onState(nil, humanoid:GetState())
end)

-- What the face shows while nothing else moves it: under every other animation, over and
-- over. A face that is to stand still stays as the mood begins, and the engine lets
-- nothing else move it.
local mood, moodId, moodStill = nil, 0, false

local function onMood()
	local head = character:FindFirstChild("Head")
	local face = head and head:FindFirstChildOfClass("FaceControls")
	local description = humanoid:FindFirstChildOfClass("HumanoidDescription")
	local id = if face and description then description.MoodAnimation else 0
	local still = id ~= 0 and description.StaticFacialAnimation
	if id == moodId and still == moodStill then
		return
	end
	moodId, moodStill = id, still
	if mood then
		mood:Stop(0)
		mood = nil
	end
	if id ~= 0 then
		local animation = Instance.new("Animation")
		animation.Name = "mood"
		animation.AnimationId = "rbxassetid://" .. string.format("%d", id)
		mood = animator:LoadAnimation(animation)
		mood.Priority = Enum.AnimationPriority.Core
		mood.Looped = true
		mood:Play(0, 1, if still then 0 else 1)
	end
end

humanoid.ApplyDescriptionFinished:Connect(onMood)
character.DescendantAdded:Connect(function(thing)
	if thing:IsA("FaceControls") then
		onMood()
	end
end)

idle:Play(0)
onState(nil, humanoid:GetState())
onHeld()
onMood()
