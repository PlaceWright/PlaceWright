-- Gives each player who arrives from the lobby a coin more, and sends them back.
local Travel = require(game:GetService("ReplicatedStorage").Shared.Travel)

Travel.onArrival(function(player, brought)
	if not brought then
		return
	end
	player:SetAttribute("Told", `in the arena with {brought.coins} coins`)
	task.wait(0.5)
	Travel.send(player, Travel.Lobby, { coins = brought.coins + 1 })
end)
