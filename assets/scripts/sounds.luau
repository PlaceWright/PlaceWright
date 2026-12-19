-- The default character sounds script: puts a sound named Died in the root part of
-- each of the local player's characters, and plays it once when the character dies.
-- Original work, written against the engine's own script API.

local Players = game:GetService("Players")

local player = Players.LocalPlayer

-- The engine's own death sound.
local DIED_SOUND = "placewright://sounds/death"

-- The characters already given their sounds, so that one heard of twice gets one.
local given = setmetatable({}, { __mode = "k" })

local function onCharacter(character)
	if given[character] then
		return
	end
	given[character] = true
	local humanoid = character:WaitForChild("Humanoid")
	local root = character:WaitForChild("HumanoidRootPart")
	local function sound(parent)
		local died = Instance.new("Sound")
		died.Name = "Died"
		died.SoundId = DIED_SOUND
		died.Parent = parent
		return died
	end
	local died = sound(root)
	humanoid.Died:Connect(function()
		-- A character that fell off the world lost its root part, and the sound
		-- with it: the character itself holds the one that plays.
		if not died:IsDescendantOf(game) then
			died = sound(character)
		end
		died:Play()
	end)
end

player.CharacterAdded:Connect(onCharacter)
if player.Character then
	task.spawn(onCharacter, player.Character)
end
