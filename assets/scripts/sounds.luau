-- The default character sounds script: gives each player's character, as this client
-- sees it, a sound for what it does, in its root part, and plays each as the character
-- does it. Original work, written against the engine's own script API.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local SoundService = game:GetService("SoundService")

-- Each sound by the name it has in the root part. A game may find it there and change it.
local SOUNDS = {
	Climbing = { clip = "climbing", loops = true },
	Died = { clip = "death" },
	FreeFalling = { clip = "falling", loops = true },
	GettingUp = { clip = "getting_up" },
	Jumping = { clip = "jumping" },
	Landing = { clip = "landing" },
	Running = { clip = "running", loops = true, speed = 1.85 },
	Splash = { clip = "splash" },
	Swimming = { clip = "swimming", loops = true, speed = 1.6 },
}
local VOLUME = 0.65
-- How near a character is heard whole, and how far it is heard at all, in studs.
local HEARD = NumberRange.new(5, 150)

-- The speeds a character must have to be heard to walk and to climb, in studs a second.
local WALKS = 0.5
local CLIMBS = 0.1
-- A fall is heard from this speed on, more each second it lasts, and so is its end.
local FALLS_FAST = 75
local LOUDER_EACH_SECOND = 0.9

local State = Enum.HumanoidStateType
-- Whether the game asks for the newer audio instances rather than a `Sound` each.
local newer = SoundService.CharacterSoundsUseNewApi == Enum.RolloutState.Enabled

type Voice = { play: () -> (), set: (boolean) -> (), volume: (number) -> (), there: () -> boolean }

local function soundOf(name, given, parent): Voice
	local sound = Instance.new("Sound")
	sound.Name = name
	sound.SoundId = "placewright://sounds/" .. given.clip
	sound.Looped = given.loops == true
	sound.PlaybackSpeed = given.speed or 1
	sound.Volume = VOLUME
	sound.RollOffMinDistance = HEARD.Min
	sound.RollOffMaxDistance = HEARD.Max
	sound.Parent = parent
	return {
		play = function()
			sound:Play()
		end,
		set = function(on)
			if sound.Playing ~= on then
				sound.Playing = on
			end
		end,
		volume = function(volume)
			sound.Volume = volume
		end,
		there = function()
			return sound:IsDescendantOf(game)
		end,
	}
end

local function playerOf(name, given, parent): Voice
	local player = Instance.new("AudioPlayer")
	player.Name = name
	player.Asset = "placewright://sounds/" .. given.clip
	player.Looping = given.loops == true
	player.PlaybackSpeed = given.speed or 1
	player.Volume = VOLUME
	player.Parent = parent
	local emitter = parent:FindFirstChildOfClass("AudioEmitter")
	if not emitter then
		emitter = Instance.new("AudioEmitter")
		emitter.DistanceAttenuationMode = Enum.DistanceAttenuationMode.Inverse
		emitter.DistanceAttenuationBounds = HEARD
		emitter.Parent = parent
	end
	local wire = Instance.new("Wire")
	wire.SourceInstance = player
	wire.TargetInstance = emitter
	wire.Parent = player
	return {
		play = function()
			player.TimePosition = 0
			player:Play()
		end,
		set = function(on)
			if player.IsPlaying ~= on then
				if on then
					player:Play()
				else
					player:Stop()
				end
			end
		end,
		volume = function(volume)
			player.Volume = volume
		end,
		there = function()
			return player:IsDescendantOf(game)
		end,
	}
end

local make = if newer then playerOf else soundOf

type Character = {
	character: Model,
	root: BasePart,
	humanoid: Humanoid,
	sounds: { [string]: Voice },
	state: Enum.HumanoidStateType,
	-- How fast it last fell, and how loud that is.
	falling: number,
	rush: number,
	dead: boolean,
}

-- The characters that are there now.
local characters: { [Model]: Character } = {}

local function hush(of: Character)
	for name, given in SOUNDS do
		if given.loops then
			of.sounds[name].set(false)
		end
	end
end

local function entered(of: Character, state: Enum.HumanoidStateType)
	if of.dead then
		return
	end
	local fell = of.falling
	of.state = state
	of.falling = 0
	hush(of)
	local sounds = of.sounds
	if state == State.Jumping then
		sounds.Jumping.play()
	elseif state == State.GettingUp then
		sounds.GettingUp.play()
	elseif state == State.Freefall then
		of.rush = 0
		sounds.FreeFalling.volume(0)
		sounds.FreeFalling.set(true)
	elseif state == State.Landed then
		if fell > FALLS_FAST then
			sounds.Landing.volume(math.clamp((fell - 50) / 100, 0, 1))
			sounds.Landing.play()
		end
	elseif state == State.Swimming then
		local speed = math.max(fell, math.abs(of.root.AssemblyLinearVelocity.Y))
		if speed > 1 then
			sounds.Splash.volume(math.clamp(speed / 284, 0, 1))
			sounds.Splash.play()
		end
		sounds.Swimming.set(true)
	end
end

local function goOn(of: Character, passed: number)
	local velocity = of.root.AssemblyLinearVelocity
	if of.state == State.Running or of.state == State.RunningNoPhysics then
		of.sounds.Running.set(Vector3.new(velocity.X, 0, velocity.Z).Magnitude > WALKS)
	elseif of.state == State.Climbing then
		of.sounds.Climbing.set(math.abs(velocity.Y) > CLIMBS)
	elseif of.state == State.Freefall then
		of.falling = math.max(-velocity.Y, 0)
		of.rush = if of.falling > FALLS_FAST
			then math.min(of.rush + LOUDER_EACH_SECOND * passed, 1)
			else 0
		of.sounds.FreeFalling.volume(of.rush)
	end
end

local function onCharacter(character)
	local humanoid = character:WaitForChild("Humanoid")
	local root = character:WaitForChild("HumanoidRootPart")
	-- One heard of twice, or gone while it was waited for, gets nothing.
	if characters[character] or not humanoid or not root or not character.Parent then
		return
	end
	local sounds = {}
	for name, given in SOUNDS do
		sounds[name] = make(name, given, root)
	end
	local of: Character = {
		character = character,
		root = root,
		humanoid = humanoid,
		sounds = sounds,
		state = State.None,
		falling = 0,
		rush = 0,
		dead = false,
	}
	characters[character] = of
	humanoid.StateChanged:Connect(function(_, state)
		entered(of, state)
	end)
	humanoid.Died:Connect(function()
		if of.dead then
			return
		end
		of.dead = true
		hush(of)
		-- A character that fell off the world lost its root part, and the sounds
		-- with it: the character itself holds the one that plays.
		if not sounds.Died.there() then
			sounds.Died = soundOf("Died", SOUNDS.Died, character)
		end
		sounds.Died.play()
	end)
	entered(of, humanoid:GetState())
end

local function onPlayer(player)
	player.CharacterAdded:Connect(onCharacter)
	player.CharacterRemoving:Connect(function(character)
		characters[character] = nil
	end)
	if player.Character then
		task.spawn(onCharacter, player.Character)
	end
end

Players.PlayerAdded:Connect(onPlayer)
for _, player in Players:GetPlayers() do
	task.spawn(onPlayer, player)
end

RunService.Stepped:Connect(function(_, passed)
	for character, of in characters do
		if not character.Parent then
			characters[character] = nil
		elseif not of.dead then
			goOn(of, passed)
		end
	end
end)
