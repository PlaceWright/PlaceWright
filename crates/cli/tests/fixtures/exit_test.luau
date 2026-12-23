-- The M3 exit test: read a property, change it, react to the change, wait on the scheduler.
local baseplate = workspace:WaitForChild("Baseplate")
print("size", baseplate.Size)
print("gravity", workspace.Gravity)
print("anchored before", baseplate.Anchored)

baseplate:GetPropertyChangedSignal("Transparency"):Connect(function()
	print("changed to", baseplate.Transparency)
end)

baseplate.Transparency = 0.5
print("set returned")

local waited = task.wait(0.5)
print("waited about half a second:", waited > 0.49 and waited < 0.52)

local marker = Instance.new("Folder")
marker.Name = "Marker"
marker.Parent = workspace
print("marker", marker:GetFullName(), workspace:FindFirstChild("Marker") == marker)

print("lighting", game:GetService("Lighting").Brightness, game.Lighting.Sky.SunAngularSize)
print("spawn at", workspace.SpawnLocation.Position, "clock", game.Lighting.ClockTime)
print("no host access", io == nil, not pcall(loadstring, "return 1"), os.execute == nil)
print("done at step time", math.floor(os.clock() * 60 + 0.5))
