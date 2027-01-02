-- How a player goes from one place of the game to the other, and what goes with them.
local Players = game:GetService("Players")
local TeleportService = game:GetService("TeleportService")

local Travel = {
	Lobby = 101,
	Arena = 102,
}

-- Calls `came` with each player and what they brought, those here already among them.
function Travel.onArrival(came: (player: Player, brought: any) -> ())
	local function arrived(player: Player)
		came(player, player:GetJoinData().TeleportData)
	end
	Players.PlayerAdded:Connect(arrived)
	for _, player in Players:GetPlayers() do
		task.spawn(arrived, player)
	end
end

-- Sends a player to the place with that id, with `data`.
function Travel.send(player: Player, place: number, data: any)
	local options = Instance.new("TeleportOptions")
	options:SetTeleportData(data)
	TeleportService:TeleportAsync(place, { player }, options)
end

return Travel
