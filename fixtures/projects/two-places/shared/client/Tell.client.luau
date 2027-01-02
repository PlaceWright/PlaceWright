-- Prints what the server tells this player.
local player = game:GetService("Players").LocalPlayer

local function tell()
	local told = player:GetAttribute("Told")
	if told then
		print(told)
	end
end

player:GetAttributeChangedSignal("Told"):Connect(tell)
tell()
