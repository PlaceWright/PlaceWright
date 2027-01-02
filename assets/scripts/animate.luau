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

-- The speed, in studs a second, at which the feet of our own walk do not slide, and how fast
-- what a game plays for the walk and the run alike is taken to go.
local WALK_AUTHORED_SPEED = 16
-- Below this speed the character stands.
local MOVING_ABOVE = 0.5
-- Where a game gave the run an animation of its own, the character walks up to the first of
-- these speeds and runs from the second, and between them does both, the run the more the
-- faster it goes. They are also the speeds at which a game's own walk and run play as they
-- were made.
local GAIT_SPEED = { walk = 6.4, run = 12.8 }
-- The platform's own walks and run, which our walk stands for.
local STAND_INS = { ["507777826"] = true, ["507767714"] = true, ["180426354"] = true }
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

-- Seconds an animation takes to give way to the one a game puts in its place.
local CHANGE_FADE = 0.1

-- The property of a HumanoidDescription that gives another animation for each.
local DESCRIBED = {
	idle = "IdleAnimation",
	walk = "WalkAnimation",
	run = "RunAnimation",
	jump = "JumpAnimation",
	fall = "FallAnimation",
	swim = "SwimAnimation",
	climb = "ClimbAnimation",
}

-- The priority is set here, not left to the clip, so that a developer's own clip
-- put in place of one of these layers as the original does. Idle is the lowest and plays
-- all the time; the others play over it. What the arm with a tool does goes over what the
-- body does.
local PRIORITY = {
	idle = Enum.AnimationPriority.Idle,
	walk = Enum.AnimationPriority.Movement,
	run = Enum.AnimationPriority.Movement,
	jump = Enum.AnimationPriority.Action,
	fall = Enum.AnimationPriority.Action,
	swim = Enum.AnimationPriority.Movement,
	swimidle = Enum.AnimationPriority.Movement,
	climb = Enum.AnimationPriority.Movement,
	sit = Enum.AnimationPriority.Movement,
	toolnone = Enum.AnimationPriority.Action,
	toolslash = Enum.AnimationPriority.Action2,
	toollunge = Enum.AnimationPriority.Action2,
}

-- What a tool asks for by a StringValue named toolanim.
local TOOL_MOVES = { Slash = "toolslash", Lunge = "toollunge" }

-- What plays in each state is an Animation in the value of its name in this script, where a
-- game finds it and may put another. These are all of them that play something.
local function animationsOf(name)
	local found = {}
	local holder = script:FindFirstChild(name)
	for _, child in if holder then holder:GetChildren() else {} do
		if child:IsA("Animation") and child.AnimationId ~= "" then
			table.insert(found, child)
		end
	end
	return found
end

-- One of them by chance, the likelier the greater the number in its Weight.
local function choose(name)
	local found = animationsOf(name)
	local weights, total = {}, 0
	for at, animation in found do
		local weight = animation:FindFirstChild("Weight")
		weights[at] = if weight and weight:IsA("NumberValue") then math.max(weight.Value, 0) else 1
		total += weights[at]
	end
	local left = math.random() * total
	for at, animation in found do
		left -= weights[at]
		if left <= 0 then
			return animation
		end
	end
	return found[#found]
end

-- The track of each animation of a state, by its id, and the one that plays now or did last.
local tracks = {}
local playing = {}
-- The id each track was loaded by.
local idOf = {}
local dead = false

local start, arrived

local function trackOf(name, animation)
	local id = animation.AnimationId
	local known = tracks[name]
	if not known then
		known = {}
		tracks[name] = known
	end
	if not known[id] then
		local track = animator:LoadAnimation(animation)
		track.Priority = PRIORITY[name]
		known[id] = track
		idOf[track] = id
		if GAIT_SPEED[name] then
			-- It has no length until it has come.
			track:GetPropertyChangedSignal("Length"):Connect(function()
				arrived(name, track)
			end)
		end
		if name == "idle" then
			-- Each time round it may be another's turn.
			track.DidLoop:Connect(function()
				if playing.idle == track and #animationsOf(name) > 1 then
					start(name, CHANGE_FADE)
				end
			end)
		end
	end
	return known[id]
end

local function stop(name, fade)
	if playing[name] then
		playing[name]:Stop(fade)
		playing[name] = nil
	end
end

function start(name, fade, weight)
	local animation = choose(name)
	local track = animation and trackOf(name, animation)
	if track and track == playing[name] and track.IsPlaying and track.Looped then
		return
	end
	stop(name, fade)
	if track then
		playing[name] = track
		track:Play(fade, weight or 1)
	end
end

local function atSpeed(name, rate)
	if playing[name] then
		playing[name]:AdjustSpeed(rate)
	end
end

local speed = 0
-- Which of the walk and the run it does: one, or both while the one gives way to the other.
local gaits = {}
local airborne = false
-- Which of the two swims plays, while the character swims.
local swimming = nil
-- Whether it climbs or sits.
local posture = nil

-- Whether the run is no other than the walk, which then does for both.
local function isOneGait()
	local walks, runs = animationsOf("walk"), animationsOf("run")
	local first = walks[1] or runs[1]
	for _, all in { walks, runs } do
		for _, animation in all do
			if animation.AnimationId ~= first.AnimationId then
				return false
			end
		end
	end
	return #walks > 0 or #runs == 0
end

-- How much of what it does is the run, from 0 to 1.
local function runShare()
	if isOneGait() then
		return 0
	end
	return math.clamp((speed - GAIT_SPEED.walk) / (GAIT_SPEED.run - GAIT_SPEED.walk), 0, 1)
end

-- How far through its stride a gait is, from 0 to 1, if it is in one.
local function phaseOf(name)
	local track = gaits[name] and playing[name]
	if track and track.IsPlaying and track.Length > 0 then
		return track.TimePosition / track.Length % 1
	end
	return nil
end

local function putAt(name, phase)
	local track = playing[name]
	if track and phase then
		track.TimePosition = phase * track.Length
	end
end

-- Has a gait take its share of the movement, going on from how far through the stride is.
local function setGait(name, share, phase)
	if share <= 0 then
		if gaits[name] then
			gaits[name] = nil
			stop(name, WALK_FADE)
		end
	elseif not gaits[name] then
		gaits[name] = true
		start(name, WALK_FADE, share)
		putAt(name, phase)
	elseif playing[name] and math.abs(playing[name].WeightTarget - share) > 0.005 then
		playing[name]:AdjustWeight(share, WALK_FADE)
	end
end

-- The speed at which what plays for a gait goes as it was made.
local function authoredSpeed(name)
	local id = idOf[playing[name]]
	local isOurs = string.match(id, "^placewright://animations/") or STAND_INS[string.match(id, "%d+$")]
	return if isOurs or isOneGait() then WALK_AUTHORED_SPEED else GAIT_SPEED[name]
end

-- Plays the walk and the run so that the feet keep up with the ground. While both play, a
-- stride is as long as their shares of it make it, and both take the same time over it, so
-- that they stay in step whatever the length of each.
local function keepStride(share)
	local walk, run = gaits.walk and playing.walk, gaits.run and playing.run
	if walk and run and walk.Length > 0 and run.Length > 0 then
		local walked = authoredSpeed("walk") * walk.Length
		local ran = authoredSpeed("run") * run.Length
		local strides = speed / (walked + (ran - walked) * share)
		walk:AdjustSpeed(strides * walk.Length)
		run:AdjustSpeed(strides * run.Length)
		return
	end
	for name in gaits do
		if playing[name] then
			atSpeed(name, speed / authoredSpeed(name))
		end
	end
end

-- An animation that took its time to load falls in with the other's stride.
function arrived(name, track)
	if gaits[name] and playing[name] == track and not dead then
		putAt(name, phaseOf(if name == "walk" then "run" else "walk"))
		keepStride(runShare())
	end
end

local function stopWalk()
	for name in GAIT_SPEED do
		setGait(name, 0)
	end
end

local function onGround()
	if dead or airborne or swimming or posture then
		return
	end
	if speed > MOVING_ABOVE then
		local share = runShare()
		local phase = phaseOf("walk") or phaseOf("run")
		setGait("walk", 1 - share, phase)
		setGait("run", share, phase)
		keepStride(share)
	else
		stopWalk()
	end
end

local function leaveGround()
	airborne = true
	stopWalk()
end

local function land()
	if airborne then
		airborne = false
		stop("jump", LAND_FADE)
		stop("fall", LAND_FADE)
	end
end

local function inWater(swimSpeed)
	if dead then
		return
	end
	local now = if swimSpeed > SWIMMING_ABOVE then "swim" else "swimidle"
	if swimming ~= now then
		if swimming then
			stop(swimming, SWIM_FADE)
		end
		swimming = now
		start(now, SWIM_FADE)
	end
	if now == "swim" then
		atSpeed(now, swimSpeed / SWIM_AUTHORED_SPEED)
	end
end

local function leaveWater()
	if swimming then
		stop(swimming, SWIM_FADE)
		swimming = nil
	end
end

local function setPosture(name, fade)
	if posture == name then
		return
	end
	if posture then
		stop(posture, fade)
	end
	posture = name
	if name then
		stopWalk()
		start(name, fade)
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
		setPosture(if climbs then "climb" else "sit", if climbs then CLIMB_FADE else SIT_FADE)
		return
	end
	setPosture(nil, CLIMB_FADE)
	if new == Enum.HumanoidStateType.Swimming then
		stopWalk()
		-- A jump out of the water is still in it for a moment, and goes on; it ends by
		-- itself.
		airborne = false
		stop("fall", LAND_FADE)
		inWater(0)
		return
	end
	leaveWater()
	if new == Enum.HumanoidStateType.Jumping then
		leaveGround()
		start("jump", JUMP_FADE)
	elseif new == Enum.HumanoidStateType.Freefall then
		leaveGround()
		-- A jump plays to its end and stops itself; the fall fades in under it.
		start("fall", FALL_FADE)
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
	atSpeed("climb", newSpeed / CLIMB_AUTHORED_SPEED)
end)
humanoid.StateChanged:Connect(onState)

-- The tool in the hand, and what it asks the arm to do.
local held = nil

local function onToolMove(value)
	local move = value:IsA("StringValue") and value.Name == "toolanim" and TOOL_MOVES[value.Value]
	if move then
		start(move, 0.05)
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
			start("toolnone", TOOL_FADE)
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
		stop("toolnone", TOOL_FADE)
	end
	held = tool
end

character.ChildAdded:Connect(onHeld)
character.ChildRemoved:Connect(onHeld)
humanoid.Died:Connect(function()
	dead = true
	for name in PRIORITY do
		stop(name, DEATH_FADE)
	end
end)

-- What a state plays is another now: what goes on goes on with that.
local function changed(name)
	if dead then
		return
	end
	local was = playing[name]
	if GAIT_SPEED[name] then
		local share = runShare()
		share = if name == "run" then share else 1 - share
		if gaits[name] and share > 0 then
			local phase = phaseOf(name)
			start(name, CHANGE_FADE, share)
			if playing[name] ~= was then
				putAt(name, phase)
			end
		end
		-- Which of the two it does goes by whether they are the same.
		onGround()
		return
	end
	if was and was.IsPlaying and was.Looped then
		local rate = was.Speed
		start(name, CHANGE_FADE)
		atSpeed(name, rate)
	end
end

-- What a server's script puts there is named as for a body of fifteen parts.
local function fit(animation)
	local clip = classic and string.match(animation.AnimationId, "^placewright://animations/(%w+)$")
	if clip then
		animation.AnimationId = CLIPS .. clip
	end
end

local function watch(thing)
	local holder = thing.Parent
	if holder == script and PRIORITY[thing.Name] then
		thing.ChildRemoved:Connect(function(child)
			if child:IsA("Animation") then
				changed(thing.Name)
			end
		end)
	end
	if not (thing:IsA("Animation") and holder and holder.Parent == script and PRIORITY[holder.Name]) then
		return
	end
	local name = holder.Name
	fit(thing)
	if thing.AnimationId ~= "" then
		trackOf(name, thing)
	end
	thing:GetPropertyChangedSignal("AnimationId"):Connect(function()
		if thing.Parent == holder then
			fit(thing)
			changed(name)
		end
	end)
end

-- The animation the description last named for a state, which has its own again without it.
local described = {}

-- A character that is dressed may move in a way of its own. What it wears is made for a body
-- of fifteen parts. What a game put in a state since stays.
local function describe()
	local description = humanoid:FindFirstChildOfClass("HumanoidDescription")
	for name, property in if classic then {} else DESCRIBED do
		local asset = if description then description[property] else 0
		local own = CLIPS .. if name == "run" then "walk" else name
		local was = described[name] or own
		described[name] = if asset ~= 0 then "rbxassetid://" .. string.format("%d", asset) else nil
		for _, animation in animationsOf(name) do
			if animation.AnimationId == was then
				animation.AnimationId = described[name] or own
			end
		end
	end
end

for name in PRIORITY do
	for _, animation in animationsOf(name) do
		fit(animation)
	end
end
describe()
for _, thing in script:GetDescendants() do
	watch(thing)
end
script.DescendantAdded:Connect(function(thing)
	watch(thing)
	local holder = thing:IsA("Animation") and thing.Parent
	if holder and holder.Parent == script then
		changed(holder.Name)
	end
end)
humanoid.ApplyDescriptionFinished:Connect(describe)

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

start("idle", 0)
onState(nil, humanoid:GetState())
onHeld()
onMood()
