-- The check of M4 slice 9, criterion 4: the player spawns on the spawn location, walks
-- off the edge of the baseplate, dies below the kill height and is back on the spawn
-- location after the respawn time.
local players = game:GetService("Players")
local player = players.LocalPlayer

local function tenths(n)
	return math.floor(n * 10 + 0.5) / 10
end

local function where(character)
	local at = character.HumanoidRootPart.Position
	return `{tenths(at.X)}, {tenths(at.Y)}, {tenths(at.Z)}`
end

local character = player.Character
local humanoid = character.Humanoid
print("player", player.Name, "of", #players:GetPlayers(), "respawn time", players.RespawnTime)
print("spawned", character.Name, "at", where(character), "in", character.Parent.Name)
task.wait(0.5)
print("standing at", where(character), humanoid:GetState().Name, "health", humanoid.Health)

local added = 0
player.CharacterAdded:Connect(function()
	added += 1
end)
local died
humanoid.Died:Connect(function()
	died = os.clock()
	print("died with health", humanoid.Health, "root part", character:FindFirstChild("HumanoidRootPart"))
end)

-- The baseplate is 2048 studs wide: start near its edge.
character.HumanoidRootPart.CFrame = CFrame.new(1020, 3, 0)
humanoid:Move(Vector3.new(1, 0, 0))
task.wait(0.5)
print("over the edge", character.HumanoidRootPart.Position.X > 1024, humanoid:GetState().Name)

local fresh = player.CharacterAdded:Wait()
print("respawned after", tenths(os.clock() - died), "new", fresh ~= character, "old parent", character.Parent)
print("kill height", workspace.FallenPartsDestroyHeight)
task.wait(0.5)
print("standing at", where(fresh), fresh.Humanoid:GetState().Name, "health", fresh.Humanoid.Health)
print("characters added", added, "is current", player.Character == fresh)
