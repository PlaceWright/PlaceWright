-- Says that the code runs in the world of the place file.
local Measure = require(game:GetService("ReplicatedStorage").Shared.Measure)

local ground = workspace:WaitForChild("Baseplate")
print(`{Measure.parts()} parts, the ground {ground.Size.X} studs wide`)
