//! What a player does with seats, tools and its own death reaches the server, and
//! everybody sees it.

use super::*;

/// The place, with a seat ahead of the spawn and a tool in the starter pack.
const PLACE: &str = r#"
    local tool = Instance.new("Tool")
    tool.Name = "Torch"
    local handle = Instance.new("Part")
    handle.Name, handle.Size = "Handle", Vector3.new(1, 1, 1)
    handle.Parent = tool
    tool.Parent = game:GetService("StarterPack")
    for _, signal in { "Equipped", "Unequipped", "Activated", "Deactivated" } do
        game.Players.PlayerAdded:Connect(function(player)
            player.CharacterAdded:Connect(function()
                task.wait()
                local own = player.Backpack:FindFirstChild("Torch")
                own[signal]:Connect(function() print(signal) end)
            end)
        end)
    end
    local car = Instance.new("VehicleSeat")
    car.Name, car.Anchored, car.Size = "Car", true, Vector3.new(4, 1, 4)
    car.Position = Vector3.new(200, 3, 0)
    car.Parent = workspace
"#;

impl Game {
    /// Runs a chunk on the server and gives what it printed.
    fn ask_server(&self, source: &str) -> Vec<String> {
        let before = self.server_output.borrow().len();
        self.server.run_source("ask", source);
        self.server_printed().split_off(before)
    }

    fn ask_client(&self, index: usize, source: &str) -> Vec<String> {
        let before = self.clients[index].output.borrow().len();
        self.clients[index].client.runtime.run_source("ask", source);
        self.printed(index).split_off(before)
    }
}

fn game() -> (Game, usize, usize) {
    let mut game = Game::new(place());
    game.server.run_source("place", PLACE);
    let ada = game.join("Ada");
    let bob = game.join("Bob");
    game.frames(30);
    (game, ada, bob)
}

#[test]
fn a_tool_a_client_holds_and_uses_is_held_and_used_on_the_server() {
    let (mut game, ada, bob) = game();
    let press = |game: &mut Game, key| {
        game.push_input(ada, InputEvent::KeyDown(key));
        game.frames(3);
        game.push_input(ada, InputEvent::KeyUp(key));
        game.frames(20);
    };
    let holds = r#"
        local hand = workspace.Ada.RightHand
        print(workspace.Ada:FindFirstChild("Torch"), hand:FindFirstChild("RightGrip"))
    "#;
    press(&mut game, Key::One);
    assert_eq!(game.ask_server(holds), ["Torch RightGrip"]);
    assert_eq!(game.ask_client(bob, holds), ["Torch RightGrip"]);
    assert_eq!(game.ask_client(ada, holds), ["Torch RightGrip"]);
    let button = placewright_script::MouseButton::Left;
    game.push_input(ada, InputEvent::MouseButtonDown(button));
    game.frames(2);
    game.push_input(ada, InputEvent::MouseButtonUp(button));
    game.frames(5);
    press(&mut game, Key::One);
    assert_eq!(game.ask_server(holds), ["nil nil"]);
    assert_eq!(game.ask_client(bob, holds), ["nil nil"]);
    let told = game.server_printed();
    let told: Vec<&str> = told
        .iter()
        .map(String::as_str)
        .filter(|line| ["Equipped", "Unequipped", "Activated", "Deactivated"].contains(line))
        .collect();
    assert_eq!(told, ["Equipped", "Activated", "Deactivated", "Unequipped"]);

    // Dropped, it lies in the world for all.
    press(&mut game, Key::One);
    press(&mut game, Key::Backspace);
    let lies = "print(workspace:FindFirstChild('Torch'))";
    assert_eq!(game.ask_server(lies), ["Torch"]);
    assert_eq!(game.ask_client(bob, lies), ["Torch"]);
}

#[test]
fn a_client_drives_the_seat_the_server_put_it_in_and_jumps_out() {
    let (mut game, ada, bob) = game();
    game.ask_server("workspace.Car:Sit(workspace.Ada.Humanoid)");
    game.frames(20);
    let sits = "print(workspace.Car.Occupant and workspace.Car.Occupant.Parent, (workspace.Ada.HumanoidRootPart.Position - workspace.Car.Position).Magnitude < 5)";
    assert_eq!(game.ask_server(sits), ["Ada true"]);
    assert_eq!(game.ask_client(ada, sits), ["Ada true"]);
    assert_eq!(game.ask_client(bob, sits), ["Ada true"]);
    let state = "print(game.Players.LocalPlayer.Character.Humanoid:GetState().Name)";
    assert_eq!(game.ask_client(ada, state), ["Seated"]);
    game.push_input(ada, InputEvent::KeyDown(Key::W));
    game.push_input(ada, InputEvent::KeyDown(Key::D));
    game.frames(10);
    let pedals = "print(workspace.Car.Throttle, workspace.Car.Steer)";
    assert_eq!(game.ask_server(pedals), ["1 1"]);
    game.push_input(ada, InputEvent::KeyUp(Key::W));
    game.push_input(ada, InputEvent::KeyUp(Key::D));
    game.push_input(ada, InputEvent::KeyDown(Key::Space));
    game.frames(3);
    game.push_input(ada, InputEvent::KeyUp(Key::Space));
    game.frames(20);
    let empty = "print(workspace.Car.Occupant, workspace.Ada.Humanoid.Sit, workspace.Car.Throttle)";
    assert_eq!(game.ask_server(empty), ["nil false 0"]);
    assert_eq!(game.ask_client(bob, empty), ["nil false 0"]);
}

#[test]
fn a_reset_on_the_client_is_a_death_for_all() {
    let (mut game, ada, bob) = game();
    game.clients[bob]
        .client
        .runtime
        .run_source("other", &watch_humanoid("Ada"));
    game.ask_client(
        ada,
        "game.Players.LocalPlayer.Character.Humanoid.Health = 0",
    );
    game.frames(10);
    assert_eq!(
        game.ask_server("print(workspace.Ada.Humanoid.Health)"),
        ["0"]
    );
    assert!(game.printed(bob).contains(&"died".to_owned()));
}

#[test]
fn how_a_character_is_dressed_and_a_players_stats_reach_everyone() {
    let (mut game, _, bob) = game();
    game.ask_client(
        bob,
        "workspace.Ada.Humanoid.ApplyDescriptionFinished:Connect(function(d) print('dressed', d.Shirt) end)",
    );
    game.ask_server(
        r#"
        local stats = Instance.new("Folder")
        stats.Name = "leaderstats"
        local coins = Instance.new("IntValue")
        coins.Name, coins.Value, coins.Parent = "Coins", 7, stats
        stats.Parent = game.Players.Ada
        local d = workspace.Ada.Humanoid:GetAppliedDescription()
        d.Shirt, d.HeightScale = 5, 2
        workspace.Ada.Humanoid:ApplyDescription(d)
        "#,
    );
    game.frames(30);
    let look = r#"
        local ada = workspace.Ada
        print(ada.Shirt.ShirtTemplate, ada.Humanoid.BodyHeightScale.Value, math.floor(ada.Humanoid.HipHeight * 10))
        print(ada.Humanoid:GetAppliedDescription().Shirt, game.Players.Ada.leaderstats.Coins.Value)
        print(math.abs(ada.LeftFoot.Position.Y - workspace.Bob.LeftFoot.Position.Y) < 0.3)
    "#;
    let expected = ["rbxassetid://5 2 43", "5 7", "true"];
    assert_eq!(game.ask_server(look), expected);
    assert_eq!(game.ask_client(bob, look), expected);
    assert!(game.printed(bob).contains(&"dressed 5".to_owned()));
}
