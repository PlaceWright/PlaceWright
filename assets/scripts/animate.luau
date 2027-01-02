-- The default animation script: plays idle, walk, run, jump, fall, climb, sit, one of the
-- two swims or an emote on the character it is in, from what its Humanoid is doing, and
-- holds its arm out for a tool. A head that has a face wears the mood its description
-- names. Original work, written against the engine's own script API.

local character = script.Parent
local humanoid = character:WaitForChild("Humanoid")
local animator = humanoid:WaitForChild("Animator")

-- A character of six parts has the same clips made for its own joints.
local classic = humanoid.RigType == Enum.HumanoidRigType.R6
local CLIPS = "placewright://animations/" .. if classic then "classic/" else ""

-- The speed, in studs a second, at which the feet of our own walk do not slide, and how fast
-- what a game plays for the walk and the run alike is taken to go.
local WALK_AUTHORED_SPEED = 16
-- At this speed or below it the character stands.
local MOVING_ABOVE = if classic then 0.3 else 0.75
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
-- How high the hips are of a body that all these speeds are right for: the engine's own, or
-- the one that a game's own character is made like.
local OWN_HIPS, GAME_HIPS = 2.191, 2

-- Seconds each change takes to fade.
local GROUND_FADE = 0.2
local CLIMB_FADE = 0.15
local SIT_FADE = 0.5
local TOOL_FADE = 0.1
local SWIM_FADE = 0.3
local JUMP_FADE = 0.1
local FALL_FADE = 0.2
local EMOTE_FADE = 0.1
local EMOTE_OVER_FADE = 0.15
local DEATH_FADE = 0.2
-- Seconds an animation takes to give way to the one a game puts in its place.
local CHANGE_FADE = 0.1

-- Seconds from a jump until the fall, or the water, takes over.
local JUMP_TIME = 0.31

-- The property of a HumanoidDescription that gives another animation for each.
local DESCRIBED = {
	idle = "IdleAnimation",
	walk = "WalkAnimation",
	run = "RunAnimation",
	jump = "JumpAnimation",
	fall = "FallAnimation",
	swim = "SwimAnimation",
	climb = "ClimbAnimation",
	mood = "MoodAnimation",
}

-- The priority is set here, not left to the clip, so that a developer's own clip put in
-- place of one of these layers as the original does. Of what the whole body does one plays
-- at a time, under anything a game plays. The arm with a tool and the face go over it.
local PRIORITY = {
	idle = Enum.AnimationPriority.Core,
	walk = Enum.AnimationPriority.Core,
	run = Enum.AnimationPriority.Core,
	jump = Enum.AnimationPriority.Core,
	fall = Enum.AnimationPriority.Core,
	swim = Enum.AnimationPriority.Core,
	swimidle = Enum.AnimationPriority.Core,
	climb = Enum.AnimationPriority.Core,
	sit = Enum.AnimationPriority.Core,
	toolnone = Enum.AnimationPriority.Idle,
	toolslash = Enum.AnimationPriority.Action,
	toollunge = Enum.AnimationPriority.Action,
}

-- The emotes: the value in this script each is played from, and whether it goes on until
-- something ends it. The others are over once they have been through.
local EMOTES = {
	wave = { from = "wave" },
	point = { from = "point" },
	laugh = { from = "laugh" },
	cheer = { from = "cheer" },
	[if classic then "dance1" else "dance"] = { from = "dance", goesOn = true },
	dance2 = { from = "dance2", goesOn = true },
	dance3 = { from = "dance3", goesOn = true },
}
local EMOTE_OF = {}
for _, emote in EMOTES do
	EMOTE_OF[emote.from] = emote
end

-- What a tool asks for by a StringValue named toolanim, and for how many seconds.
local TOOL_MOVES = {
	Slash = { from = "toolslash", lasts = 0.35 },
	Lunge = { from = "toollunge", lasts = 0.3 },
}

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

local start, arrived, emoteOver

local function trackOf(name, animation)
	local id = animation.AnimationId
	local known = tracks[name]
	if not known then
		known = {}
		tracks[name] = known
	end
	if not known[id] then
		local track = animator:LoadAnimation(animation)
		track.Priority = PRIORITY[name] or Enum.AnimationPriority.Core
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
		elseif EMOTE_OF[name] then
			track.DidLoop:Connect(function()
				emoteOver(name, track)
			end)
			track.Stopped:Connect(function()
				-- One that a script stopped leaves the character as it is.
				if track.TimePosition >= track.Length then
					emoteOver(name, track)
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

function start(name, fade, weight, given)
	local animation = given or choose(name)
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

-- What the body does: "ground" for the walk and the run, "emote", or the name of what plays.
local body = nil
-- The emote that plays, or the last that did.
local emoting = nil
-- How fast it goes over the ground.
local speed = 0
-- Which of the walk and the run it does: one, or both while the one gives way to the other.
local gaits = {}
-- What goes on once a jump is over, while one is not.
local afterJump = nil

-- How much larger than the body the speeds here are right for this one is.
local function scale()
	if classic or not humanoid.AutomaticScalingEnabled then
		return 1
	end
	local hips = if game:GetService("StarterPlayer"):FindFirstChild("StarterCharacter") then GAME_HIPS else OWN_HIPS
	local dampening = script:FindFirstChild("ScaleDampeningPercent")
	local share = if dampening and dampening:IsA("NumberValue") then dampening.Value else 1
	return math.max(1 + (humanoid.HipHeight / hips - 1) * share, 0.01)
end

-- How fast it goes for its size.
local function pace()
	return speed / scale()
end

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
	return math.clamp((pace() - GAIT_SPEED.walk) / (GAIT_SPEED.run - GAIT_SPEED.walk), 0, 1)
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
local function setGait(name, share, phase, fade)
	if share <= 0 then
		if gaits[name] then
			gaits[name] = nil
			stop(name, fade or GROUND_FADE)
		end
	elseif not gaits[name] then
		gaits[name] = true
		start(name, GROUND_FADE, share)
		putAt(name, phase)
	elseif playing[name] and math.abs(playing[name].WeightTarget - share) > 0.005 then
		playing[name]:AdjustWeight(share, GROUND_FADE)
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
		local strides = pace() / (walked + (ran - walked) * share)
		walk:AdjustSpeed(strides * walk.Length)
		run:AdjustSpeed(strides * run.Length)
		return
	end
	for name in gaits do
		if playing[name] then
			atSpeed(name, pace() / authoredSpeed(name))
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

-- Has the body do another thing, in place of what it did.
local function enter(new, fade)
	if body == new then
		return
	end
	if body == "ground" then
		for name in GAIT_SPEED do
			setGait(name, 0, nil, fade)
		end
	elseif body == "emote" then
		stop(emoting, fade)
	elseif body then
		stop(body, fade)
	end
	body = new
	if new ~= "ground" and new ~= "emote" then
		start(new, fade)
	end
end

local function onGround()
	if pace() > MOVING_ABOVE then
		enter("ground", GROUND_FADE)
		local share = runShare()
		local phase = phaseOf("walk") or phaseOf("run")
		setGait("walk", 1 - share, phase)
		setGait("run", share, phase)
		keepStride(share)
	elseif body ~= "emote" then
		enter("idle", GROUND_FADE)
	end
end

local function inWater(swimSpeed)
	local now = if swimSpeed > SWIMMING_ABOVE then "swim" else "swimidle"
	enter(now, SWIM_FADE)
	if now == "swim" then
		atSpeed(now, swimSpeed / SWIM_AUTHORED_SPEED)
	end
end

local function fall()
	enter("fall", FALL_FADE)
end

-- An emote is through: a dance goes on, with any of its animations, and the others are over.
function emoteOver(name, track)
	if dead or body ~= "emote" or emoting ~= name or playing[name] ~= track then
		return
	end
	local emote = EMOTE_OF[name]
	if emote.isGiven and track.Looped then
		return
	elseif emote.goesOn then
		start(name, EMOTE_OVER_FADE)
	else
		enter("idle", EMOTE_OVER_FADE)
	end
end

local States = Enum.HumanoidStateType
-- The states that are something else than being on the ground.
local OFF_GROUND = {
	[States.Climbing] = true,
	[States.Seated] = true,
	[States.Swimming] = true,
	[States.Jumping] = true,
	[States.Freefall] = true,
}

local function onState(_, new)
	if dead then
		return
	end
	if new == States.Jumping then
		enter("jump", JUMP_FADE)
		local after = {}
		afterJump = after
		task.delay(JUMP_TIME, function()
			if afterJump == after then
				afterJump = nil
				if after.go and not dead then
					after.go()
				end
			end
		end)
		return
	end
	if new == States.GettingUp and afterJump then
		-- It leaves the water so.
		return
	end
	if new == States.Freefall or new == States.Swimming then
		local go = if new == States.Freefall then fall else function()
			inWater(0)
		end
		-- A jump out of the water is still in it for a moment, and goes on.
		if afterJump then
			afterJump.go = go
		else
			go()
		end
		return
	end
	afterJump = nil
	if new == States.Climbing then
		enter("climb", CLIMB_FADE)
	elseif new == States.Seated then
		enter("sit", SIT_FADE)
	else
		onGround()
	end
end

humanoid.Running:Connect(function(newSpeed)
	speed = newSpeed
	if not dead and not OFF_GROUND[humanoid:GetState()] then
		onGround()
	end
end)
humanoid.Swimming:Connect(function(newSpeed)
	if not dead and not afterJump and humanoid:GetState() == States.Swimming then
		inWater(newSpeed)
	end
end)
humanoid.Climbing:Connect(function(newSpeed)
	atSpeed("climb", newSpeed / CLIMB_AUTHORED_SPEED)
end)
humanoid.StateChanged:Connect(onState)

-- What a game asks for by the PlayEmote in this script, with the name of an emote or an
-- Animation of its own: whether it plays, and its track. A character that does not stand
-- plays none, and then there is no answer.
local function playEmote(emote)
	if dead or body ~= "idle" and body ~= "emote" then
		return
	end
	local name, animation
	if typeof(emote) == "string" and EMOTES[emote] then
		name = EMOTES[emote].from
		if #animationsOf(name) == 0 then
			return false
		end
	elseif typeof(emote) == "Instance" and emote:IsA("Animation") and not classic then
		-- One of that name again has the same track.
		name, animation = "emote " .. emote.Name, emote
		EMOTE_OF[name] = { from = name, isGiven = true }
	else
		return false
	end
	if body == "emote" then
		stop(emoting, EMOTE_FADE)
	else
		enter("emote", EMOTE_FADE)
	end
	emoting = name
	start(name, EMOTE_FADE, 1, animation)
	return true, playing[name]
end

local asked = script:FindFirstChild("PlayEmote")
if asked and asked:IsA("BindableFunction") then
	asked.OnInvoke = playEmote
end

-- The tool in the hand, and what it asked the arm to do last.
local held, moving = nil, nil

local function stopMoving()
	if moving then
		stop(moving.from, TOOL_FADE)
		moving = nil
	end
end

-- What is asked is taken out of the tool, so that it can be asked again.
local function onToolMove(value)
	if not (value:IsA("StringValue") and value.Name == "toolanim") then
		return
	end
	local move = TOOL_MOVES[value.Value]
	value.Parent = nil
	if not move or dead then
		return
	end
	stopMoving()
	stop("toolnone", TOOL_FADE)
	local now = { from = move.from }
	moving = now
	start(move.from, 0.05)
	task.delay(move.lasts, function()
		if moving == now and not dead then
			stopMoving()
			start("toolnone", TOOL_FADE)
		end
	end)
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
		stopMoving()
		stop("toolnone", TOOL_FADE)
	end
	held = tool
end

character.ChildAdded:Connect(onHeld)
character.ChildRemoved:Connect(onHeld)
humanoid.Died:Connect(function()
	dead = true
	for name in table.clone(playing) do
		stop(name, DEATH_FADE)
	end
end)

-- What the face shows while nothing else moves it: the animation of the mood in this
-- script, over and over. A face that is to stand still stays as the mood begins, and the
-- engine lets nothing else move it.
local mood, moodId, moodStill = nil, "", false

local function onMood()
	local head = character:FindFirstChild("Head")
	local face = head and head:FindFirstChildOfClass("FaceControls")
	local animation = if face then choose("mood") else nil
	local id = if animation then animation.AnimationId else ""
	local description = humanoid:FindFirstChildOfClass("HumanoidDescription")
	local still = id ~= "" and description ~= nil and description.StaticFacialAnimation
	if id == moodId and still == moodStill then
		return
	end
	moodId, moodStill = id, still
	if mood then
		mood:Stop(0)
		mood = nil
	end
	if animation then
		mood = animator:LoadAnimation(animation)
		mood.Priority = Enum.AnimationPriority.Idle
		mood.Looped = true
		mood:Play(0, 1, if still then 0 else 1)
	end
end

-- What a state plays is another now: what goes on goes on with that.
local function changed(name)
	if name == "mood" and not dead then
		onMood()
	end
	-- An emote goes on with another once it has been through.
	if dead or not PRIORITY[name] then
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
		if body == "ground" then
			onGround()
		end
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

-- Whether a value of that name in this script says what plays.
local function plays(name)
	return PRIORITY[name] or EMOTE_OF[name] or name == "mood"
end

local function watch(thing)
	local holder = thing.Parent
	if holder == script and plays(thing.Name) then
		thing.ChildRemoved:Connect(function(child)
			if child:IsA("Animation") then
				changed(thing.Name)
			end
		end)
	end
	if not (thing:IsA("Animation") and holder and holder.Parent == script and plays(holder.Name)) then
		return
	end
	local name = holder.Name
	fit(thing)
	-- It is loaded before it is wanted; of the emotes only a game's own are.
	local isOurs = string.match(thing.AnimationId, "^placewright:")
	if thing.AnimationId ~= "" and (PRIORITY[name] or EMOTE_OF[name] and not isOurs) then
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
	for name, property in if classic then { mood = DESCRIBED.mood } else DESCRIBED do
		local asset = if description then description[property] else 0
		local own = if name == "mood" then "" else CLIPS .. if name == "run" then "walk" else name
		local was = described[name] or own
		described[name] = if asset ~= 0 then "rbxassetid://" .. string.format("%d", asset) else nil
		local holder = script:FindFirstChild(name)
		for _, animation in if holder then holder:GetChildren() else {} do
			if animation:IsA("Animation") and animation.AnimationId == was then
				animation.AnimationId = described[name] or own
			end
		end
	end
end

for _, holder in script:GetChildren() do
	if plays(holder.Name) then
		for _, animation in animationsOf(holder.Name) do
			fit(animation)
		end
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
humanoid.ApplyDescriptionFinished:Connect(onMood)
character.DescendantAdded:Connect(function(thing)
	if thing:IsA("FaceControls") then
		onMood()
	end
end)

enter("idle", 0)
onState(nil, humanoid:GetState())
onHeld()
onMood()
