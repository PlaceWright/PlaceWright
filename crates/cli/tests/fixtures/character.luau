-- The check of M4 slice 5: a character put together by this script is moved by the
-- engine. It lands on the spawn location, walks off it and jumps.
local starter = game:GetService("StarterPlayer")

-- The player's own character stands where this one is to land.
local player = game:GetService("Players").LocalPlayer
if player and player.Character then
	player.Character:Destroy()
end

local character = Instance.new("Model")
character.Name = "Character"
local root = Instance.new("Part")
root.Name = "HumanoidRootPart"
root.Size = Vector3.new(2, 2, 1)
root.Transparency = 1
root.CFrame = CFrame.new(0, 8, 0)
root.Parent = character
character.PrimaryPart = root
local humanoid = Instance.new("Humanoid")
humanoid.RigType = Enum.HumanoidRigType.R15
humanoid.HipHeight = 2
humanoid.WalkSpeed = starter.CharacterWalkSpeed
humanoid.UseJumpPower = starter.CharacterUseJumpPower
humanoid.JumpHeight = starter.CharacterJumpHeight
humanoid.MaxSlopeAngle = starter.CharacterMaxSlopeAngle
humanoid.Parent = character
character.Parent = workspace

local function tenths(n)
	return math.floor(n * 10 + 0.5) / 10
end

humanoid.StateChanged:Connect(function(old, new)
	print("state", old.Name, "to", new.Name)
end)

task.wait(1)
-- The spawn location's top is at 1; the root part stands 3 above what is under it.
print("standing at", tenths(root.Position.Y), "on", humanoid.FloorMaterial.Name)

humanoid:Move(Vector3.new(1, 0, 0))
task.wait(1)
print("walking", humanoid.MoveDirection, "at", tenths(root.Position.X), tenths(root.Position.Y))
print("facing", tenths(root.CFrame.LookVector.X), tenths(root.CFrame.LookVector.Z))

humanoid:Move(Vector3.zero)
task.wait(0.5)
local ground = root.Position.Y
local top = ground
local watching = game:GetService("RunService").Heartbeat:Connect(function()
	top = math.max(top, root.Position.Y)
end)
humanoid.Jump = true
task.wait(1)
watching:Disconnect()
print("jumped", tenths(top - ground), "and stands at", tenths(root.Position.Y))
print("state", humanoid:GetState().Name)
