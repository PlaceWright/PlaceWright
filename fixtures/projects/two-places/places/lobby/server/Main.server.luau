-- Sends each newcomer to the arena, and greets the one who comes back.
local Travel = require(game:GetService("ReplicatedStorage").Shared.Travel)

Travel.onArrival(function(player, brought)
	if brought then
		player:SetAttribute("Told", `back in the lobby with {brought.coins} coins`)
		return
	end
	Travel.send(player, Travel.Arena, { coins = 3 })
end)
