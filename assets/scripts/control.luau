-- The default control script: the keyboard walks and jumps the local player's
-- character. Original work, written against the engine's own script API.
--
-- W, A, S, D and the up and down arrows walk, relative to the camera. Space jumps,
-- and jumps again on landing for as long as it is held.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer

-- Where in a frame the keys are read: before the camera moves.
local RENDER_PRIORITY = 100

local FORWARD = { Enum.KeyCode.W, Enum.KeyCode.Up }
local BACK = { Enum.KeyCode.S, Enum.KeyCode.Down }
local LEFT = { Enum.KeyCode.A }
local RIGHT = { Enum.KeyCode.D }

-- Whether a key is held for the game, and not to type in a text box.
local function isDown(key)
	return UserInputService:IsKeyDown(key) and not UserInputService:GetFocusedTextBox()
end

local function held(keys)
	for _, key in keys do
		if isDown(key) then
			return true
		end
	end
	return false
end

local humanoid = nil
-- Whether the last frame steered the character, so that it is stopped once when the
-- place takes the controls away.
local steering = false

local function onCharacter(character)
	humanoid = nil
	steering = false
	local found = character:WaitForChild("Humanoid", 10)
	if found and player.Character == character then
		humanoid = found
	end
end

local function update()
	if not humanoid or humanoid.Parent == nil then
		return
	end
	-- A place that sets the movement mode to Scriptable moves the character itself.
	local takenAway = player.DevComputerMovementMode == Enum.DevComputerMovementMode.Scriptable
	if takenAway or humanoid.Health <= 0 then
		if steering then
			steering = false
			humanoid:Move(Vector3.zero, false)
		end
		return
	end
	local x = (held(RIGHT) and 1 or 0) - (held(LEFT) and 1 or 0)
	local z = (held(BACK) and 1 or 0) - (held(FORWARD) and 1 or 0)
	steering = true
	-- Relative to the camera: -Z is the way it faces along the ground.
	humanoid:Move(Vector3.new(x, 0, z), true)
	if isDown(Enum.KeyCode.Space) then
		humanoid.Jump = true
	end
end

RunService:BindToRenderStep("DefaultControl", RENDER_PRIORITY, update)
player.CharacterAdded:Connect(onCharacter)
if player.Character then
	onCharacter(player.Character)
end
