-- Says in the page's console what the devices tell the game, for `devices.mjs`.
local Input = game:GetService("UserInputService")
local Haptics = game:GetService("HapticService")
local player = game:GetService("Players").LocalPlayer
local gui = player:WaitForChild("PlayerGui")

local screen = Instance.new("ScreenGui")
screen.Name = "Test"
screen.IgnoreGuiInset = true
local box = Instance.new("TextBox")
box.Position = UDim2.fromOffset(300, 20)
box.Size = UDim2.fromOffset(200, 40)
box.Text = ""
box.ClearTextOnFocus = false
box.Parent = screen
local button = Instance.new("TextButton")
button.Position = UDim2.fromOffset(300, 80)
button.Size = UDim2.fromOffset(200, 40)
button.Text = "Press"
button.Parent = screen
screen.Parent = gui

box.Focused:Connect(function() print("SAID focused") end)
box.FocusLost:Connect(function(entered) print(`SAID typed "{box.Text}" {entered}`) end)
button.Activated:Connect(function(input) print(`SAID pressed {input.UserInputType.Name}`) end)
Input.TouchPinch:Connect(function(_, scale, _, state)
	if state == Enum.UserInputState.End then
		print(`SAID pinched {scale > 1.2}`)
	end
end)
Input.GamepadConnected:Connect(function(pad)
	print(`SAID gamepad {pad.Name} {Input:GetStringForKeyCode(Enum.KeyCode.ButtonA)}`)
	Haptics:SetMotor(pad, Enum.VibrationMotor.Large, 0.5)
end)
Input.GamepadDisconnected:Connect(function(pad) print(`SAID gone {pad.Name}`) end)
Input.LastInputTypeChanged:Connect(function(kind) print(`SAID last {kind.Name}`) end)
print(`SAID touch {Input.TouchEnabled} mouse {Input.MouseEnabled} keyboard {Input.KeyboardEnabled}`)

-- What the page's audio plays, once a finger has let it, comes back measured.
local tune = Instance.new("AudioPlayer")
tune.Asset = "placewright://sounds/falling"
tune.Looping = true
tune.Parent = workspace
local meter = Instance.new("AudioAnalyzer")
meter.Parent = workspace
local out = Instance.new("AudioDeviceOutput")
out.Parent = workspace
for _, to in { meter, out } do
	local wire = Instance.new("Wire")
	wire.SourceInstance = tune
	wire.TargetInstance = to
	wire.Parent = workspace
end
tune:Play()
task.spawn(function()
	while meter.RmsLevel < 0.01 do
		task.wait()
	end
	local loudest = 0
	for _, level in meter:GetSpectrum() do
		loudest = math.max(loudest, level)
	end
	print(`SAID heard {#meter:GetSpectrum()} {loudest > 0} {tune.TimeLength}`)
end)

local jump = gui:WaitForChild("TouchGui"):WaitForChild("TouchControlFrame"):WaitForChild("JumpButton")
task.wait(0.5)
local middle = jump.AbsolutePosition + jump.AbsoluteSize / 2 + game:GetService("GuiService"):GetGuiInset()
print(`SAID jump {middle.X} {middle.Y}`)
