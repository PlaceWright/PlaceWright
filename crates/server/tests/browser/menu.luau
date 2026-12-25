-- Says in the page's console what the core menu tells the game, for `menu.mjs`.
local Gui = game:GetService("GuiService")
local Input = game:GetService("UserInputService")
local Settings = UserSettings():GetService("UserGameSettings")

Gui.MenuOpened:Connect(function() print(`SAID opened {Gui.MenuIsOpen}`) end)
Gui.MenuClosed:Connect(function() print(`SAID closed {Gui.MenuIsOpen}`) end)
Settings.FullscreenChanged:Connect(function(is) print(`SAID fullscreen {is} {Settings:InFullScreen()}`) end)
Settings:GetPropertyChangedSignal("SavedQualityLevel"):Connect(function()
	print(`SAID quality {Settings.SavedQualityLevel.Name}`)
end)
Input.InputBegan:Connect(function(input)
	if input.UserInputType == Enum.UserInputType.Keyboard then
		print(`SAID down {input.KeyCode.Name}`)
	end
end)
Input.InputBegan:Connect(function(input)
	if input.KeyCode == Enum.KeyCode.K then
		game:GetService("ReplicatedStorage"):WaitForChild("Out"):FireServer()
	end
end)
Input.InputEnded:Connect(function(input)
	if input.UserInputType == Enum.UserInputType.Keyboard then
		print(`SAID up {input.KeyCode.Name}`)
	end
end)
-- T takes the top bar away and brings it back.
local StarterGui = game:GetService("StarterGui")
Input.InputBegan:Connect(function(input)
	if input.KeyCode == Enum.KeyCode.T then
		StarterGui:SetCore("TopbarEnabled", not StarterGui:GetCore("TopbarEnabled"))
	end
end)
local reset = Instance.new("BindableEvent")
reset.Event:Connect(function() print("SAID reset") end)
StarterGui:SetCore("ResetButtonCallback", reset)
task.wait(0.5)
print(`SAID bar {Gui.TopbarInset.Min.X}`)
-- What the game has of the engine's own interface, when a script has asked for all of it.
StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.All, true)
StarterGui:SetCore("ChatActive", true)
task.wait(0.2)
local list = game:GetService("Players").LocalPlayer.PlayerGui:FindFirstChild("DefaultPlayerListButton")
print(`HAS chat {StarterGui:GetCore("ChatActive")} list {list ~= nil} bar {Gui.TopbarInset.Min.X}`)
Input.InputBegan:Connect(function(input)
	if input.KeyCode == Enum.KeyCode.Slash then
		task.wait(0.2)
		print(`SAID typing {Input:GetFocusedTextBox() ~= nil}`)
	end
end)
