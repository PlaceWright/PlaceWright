-- The default animation script: plays idle, walk, jump, fall, or one of the two swims
-- on the character it is in, from what its Humanoid is doing. Original work, written against the
-- engine's own script API.

local character = script.Parent
local humanoid = character:WaitForChild("Humanoid")
local animator = humanoid:WaitForChild("Animator")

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
-- Seconds each change takes to fade.
local SWIM_FADE = 0.3
local WALK_FADE = 0.15
local JUMP_FADE = 0.1
local FALL_FADE = 0.3
local LAND_FADE = 0.1
local DEATH_FADE = 0.2

-- The priority is set here, not left to the clip, so that a developer's own clip
-- put in place of one of these layers as the original does.
local function load(name, priority)
	local animation = Instance.new("Animation")
	animation.Name = name
	animation.AnimationId = "placewright://animations/" .. name
	local track = animator:LoadAnimation(animation)
	track.Priority = priority
	return track
end

-- Idle is the lowest priority and plays all the time; the others play over it.
local idle = load("idle", Enum.AnimationPriority.Idle)
local walk = load("walk", Enum.AnimationPriority.Movement)
local jump = load("jump", Enum.AnimationPriority.Action)
local fall = load("fall", Enum.AnimationPriority.Action)
local swim = load("swim", Enum.AnimationPriority.Movement)
local tread = load("swimidle", Enum.AnimationPriority.Movement)

local speed = 0
local walking = false
local airborne = false
-- Which of the two swims plays, while the character swims.
local swimming = nil
local dead = false

local function onGround()
	if dead or airborne or swimming then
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

local function onState(_, new)
	if dead then
		return
	end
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
humanoid.StateChanged:Connect(onState)
humanoid.Died:Connect(function()
	dead = true
	for _, track in { idle, walk, jump, fall, swim, tread } do
		track:Stop(DEATH_FADE)
	end
end)

idle:Play(0)
onState(nil, humanoid:GetState())
