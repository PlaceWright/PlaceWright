//! A game of two places whose servers teleport every player from the lobby to the arena
//! and back, as files and a project file: for tests that package a game.

use std::path::{Path, PathBuf};

use crate::remotes::scripted;

/// What the places' servers print, in the order they do: what each trip brought.
pub const CHECKS: [&str; 2] = [
    "check: in 102 of 5 from 101 with 3 lamp",
    "check: back in 101 of 5 from 102 with 7",
];

/// The lobby sends each newcomer on, and says what one who comes back brought.
const LOBBY: &str = r#"
local teleports = game:GetService("TeleportService")
game:GetService("Players").PlayerAdded:Connect(function(player)
    local join = player:GetJoinData()
    if join.SourcePlaceId then
        print(`check: back in {game.PlaceId} of {game.GameId} from {join.SourcePlaceId}`
            .. ` with {join.TeleportData.score}`)
        return
    end
    local options = Instance.new("TeleportOptions")
    options:SetTeleportData({ level = 3, items = { "rope", "lamp" } })
    teleports:TeleportAsync(102, { player }, options)
end)
"#;

/// The arena says what a player brought, and sends it back once it has a character.
const ARENA: &str = r#"
local teleports = game:GetService("TeleportService")
game:GetService("Players").PlayerAdded:Connect(function(player)
    local join = player:GetJoinData()
    local data = join.TeleportData
    print(`check: in {game.PlaceId} of {game.GameId} from {join.SourcePlaceId}`
        .. ` with {data.level} {data.items[2]}`)
    if not player.Character then player.CharacterAdded:Wait() end
    task.wait(0.5)
    teleports:TeleportAsync(101, { player }, (function()
        local options = Instance.new("TeleportOptions")
        options:SetTeleportData({ score = 7 })
        return options
    end)())
end)
"#;

/// Writes the game's two places and its project file into `folder`, and gives the
/// project file.
pub fn write(folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::write(folder.join("lobby.rbxlx"), scripted("", LOBBY))?;
    std::fs::write(folder.join("arena.rbxlx"), scripted("", ARENA))?;
    let project = folder.join("placewright.toml");
    std::fs::write(
        &project,
        "[game]\nname = \"Two Places\"\nid = 5\n\n\
         [[places]]\nid = 101\nfile = \"lobby.rbxlx\"\nstart = true\n\n\
         [[places]]\nid = 102\nfile = \"arena.rbxlx\"\n",
    )?;
    Ok(project)
}
