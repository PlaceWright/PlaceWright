-- What is welded to a limb of the player's character goes where the limb goes.
local Players = game:GetService("Players")
local player = Players.LocalPlayer or Players.PlayerAdded:Wait()
local character = player.Character or player.CharacterAdded:Wait()
local humanoid = character:WaitForChild("Humanoid")
local hand = character:WaitForChild("RightHand")

local lamp = Instance.new("Part")
lamp.Name = "Lamp"
lamp.Size = Vector3.new(0.5, 0.5, 0.5)
lamp.CanCollide = false
lamp.CFrame = hand.CFrame * CFrame.new(0, -1, 0)
local weld = Instance.new("WeldConstraint")
weld.Part0 = hand
weld.Part1 = lamp
weld.Parent = lamp
lamp.Parent = workspace

-- One inside the character goes along just the same.
local ring = lamp:Clone()
ring.Name = "Ring"
ring.WeldConstraint.Part0 = hand
ring.WeldConstraint.Part1 = ring
ring.Parent = character

task.wait(0.5)
local from = hand.Position.X
humanoid:Move(Vector3.new(1, 0, 0))
task.wait(1)
local held = hand.CFrame * Vector3.new(0, -1, 0)
print("the hand moved", hand.Position.X - from > 5)
print("the lamp is held", (lamp.Position - held).Magnitude < 0.01)
print("the ring is held", (ring.Position - held).Magnitude < 0.01)
