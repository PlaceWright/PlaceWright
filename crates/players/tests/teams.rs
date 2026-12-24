//! Teams: who is on which, and how one changes.

mod support;

use placewright_script::User;
use support::{baseplate, World};

const TEAMS: &str = r#"
local Teams = game:GetService("Teams")
for _, name in { "Bright red", "Bright blue" } do
    local team = Instance.new("Team")
    team.Name = name
    team.TeamColor = BrickColor.new(name)
    team.PlayerAdded:Connect(function(player) print(name, "+", player) end)
    team.PlayerRemoved:Connect(function(player) print(name, "-", player) end)
    team.Parent = Teams
end
"#;

fn place() -> World {
    let world = World::over(baseplate());
    world.run(TEAMS);
    world
}

#[test]
fn a_joining_player_goes_to_the_smallest_team() {
    let world = place();
    world.join();
    let other = User {
        name: "Other".to_owned(),
        user_id: 2,
        ..User::default()
    };
    world.runtime.add_player(&other).unwrap();
    world.steps(2);
    world.run(
        r#"
        local Players, Teams = game.Players, game:GetService("Teams")
        for _, player in Players:GetPlayers() do
            print(player, player.Team, player.TeamColor, player.Neutral)
        end
        print(#Teams:GetTeams(), #Teams["Bright red"]:GetPlayers())
        "#,
    );
    let mut printed = world.printed();
    printed.sort();
    assert_eq!(
        printed,
        [
            "2 1",
            "Bright blue + Other",
            "Bright red + Player",
            "Other Bright blue Bright blue false",
            "Player Bright red Bright red false",
        ]
    );
}

#[test]
fn each_of_the_three_properties_changes_the_others_at_once() {
    let world = place();
    world.join();
    world.steps(2);
    world.clear_output();
    world.run(
        r#"
        local player, Teams = game.Players.LocalPlayer, game:GetService("Teams")
        local function say() print(player.Team, player.TeamColor, player.Neutral) end
        player.Team = Teams["Bright blue"] say()
        player.TeamColor = BrickColor.new("Bright red") say()
        player.Neutral = true say()
        player.Neutral = false say()
        player.Team = nil say()
        "#,
    );
    let said: Vec<String> = world
        .printed()
        .into_iter()
        .filter(|line| !line.contains('+') && !line.contains('-'))
        .collect();
    assert_eq!(
        said,
        [
            "Bright blue Bright blue false",
            "Bright red Bright red false",
            "nil Bright red true",
            "Bright red Bright red false",
            "nil Bright red true",
        ]
    );
}

#[test]
fn a_team_spawn_changes_the_team_of_who_touches_it_and_players_spawn_on_their_own() {
    let world = place();
    world.join();
    world.steps(2);
    world.run(
        r#"
        local pad = Instance.new("SpawnLocation")
        pad.Name, pad.Anchored, pad.Neutral = "Blue", true, false
        pad.Size, pad.Position = Vector3.new(12, 1, 12), Vector3.new(60, 0.5, 0)
        pad.TeamColor = BrickColor.new("Bright blue")
        pad.AllowTeamChangeOnTouch = true
        pad.Parent = workspace
        workspace.SpawnLocation.Neutral = false
        workspace.SpawnLocation.TeamColor = BrickColor.new("Bright red")
        local player = game.Players.LocalPlayer
        player.Character.HumanoidRootPart.CFrame = CFrame.new(60, 4.2, 0)
        "#,
    );
    world.steps(5);
    world.clear_output();
    world.run(
        r#"
        local player = game.Players.LocalPlayer
        print(player.Team)
        player:LoadCharacter()
        print(math.round(player.Character.HumanoidRootPart.Position.X))
        "#,
    );
    world.steps(1);
    assert_eq!(world.printed(), ["Bright blue", "60"]);
}
