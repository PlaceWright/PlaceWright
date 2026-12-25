//! Criterion 4: a player spawns on the spawn location, and falling off the edge or
//! dying brings a fresh character back to it.

use crate::support::{World, RESPAWN_STEPS};
use placewright_core::humanoid::HumanoidState;
use placewright_core::Value;

/// The pad's top is at 1, the hip height is 2.191 and the root part is 2 tall.
const STANDING: f32 = 4.191;

const WATCH: &str = r#"
    local player = game:GetService("Players").LocalPlayer
    local function watch(character)
        print("added", character.Name, character.Parent.Name, player.Character == character)
        local humanoid = character:WaitForChild("Humanoid")
        humanoid.Died:Connect(function()
            print("died", humanoid.Health, humanoid:GetState().Name)
        end)
        humanoid.HealthChanged:Connect(function(health)
            print("health", health)
        end)
    end
    player.CharacterAdded:Connect(watch)
    player.CharacterRemoving:Connect(function(character)
        print("removing", character.Name)
    end)
    if player.Character then
        watch(player.Character)
    end
"#;

fn on_the_pad(world: &World) {
    let [x, y, z] = world.position();
    assert!(x.abs() < 0.01 && z.abs() < 0.01, "{x} {z}");
    assert!((y - STANDING).abs() < 0.01, "{y}");
}

#[test]
fn the_character_appears_on_the_spawn_pad() {
    let world = World::over(crate::support::baseplate());
    world.run(
        r#"
        local players = game:GetService("Players")
        print("before", players.LocalPlayer, #players:GetPlayers())
        players.PlayerAdded:Connect(function(player)
            print("joined", player.Name, player.DisplayName, player.UserId, player == players.LocalPlayer)
            print("has", player.PlayerGui.ClassName, player.PlayerScripts.ClassName, player.Backpack.ClassName)
            player.CharacterAdded:Connect(function(character)
                print("added", character.Name, character.Parent.Name, player.Character == character)
                print("holds", character.Humanoid.ClassName, character.Humanoid.Animator.ClassName, character.HumanoidRootPart.ClassName)
                print("is", players:GetPlayerFromCharacter(character) == player, character.Humanoid.DisplayName)
            end)
        end)
        "#,
    );
    let player = world.join();
    assert_eq!(
        world.printed(),
        [
            "before nil 0",
            "joined Player Player 1 true",
            "has PlayerGui PlayerScripts Backpack",
            "added Player Workspace true",
            "holds Humanoid Animator Part",
            "is true Player",
        ]
    );
    assert_eq!(player, world.player());
    let character = world.character().unwrap();
    assert_eq!(world.get(character, "Name"), Value::string("Player"));

    // It is put where it stands, and stays there.
    on_the_pad(&world);
    world.steps(60);
    on_the_pad(&world);
    assert_eq!(world.state(), HumanoidState::Running);
    assert_eq!(world.get(world.humanoid(), "Health"), Value::Number(100.0));
    // The place's own numbers: a jump by height.
    assert_eq!(
        world.get(world.humanoid(), "UseJumpPower"),
        Value::Bool(false)
    );
    // Every part of the rig is there and placed from the root.
    let head = world.child(character, "Head").unwrap();
    let head_y = world.cframe(head).position[1];
    assert!(head_y > STANDING + 1.0, "{head_y}");
}

#[test]
fn walking_off_the_edge_respawns_on_the_pad() {
    let world = World::joined();
    world.run(WATCH);
    world.steps(10);
    let first = world.character().unwrap();
    // The floor is 2048 wide: put the character near its edge and walk off.
    world.run(
        r#"
        local character = game:GetService("Players").LocalPlayer.Character
        character.HumanoidRootPart.CFrame = CFrame.new(1020, 3, 0)
        character.Humanoid:Move(Vector3.new(1, 0, 0))
        "#,
    );
    world.steps(30);
    assert_eq!(world.state(), HumanoidState::Freefall);
    assert!(world.position()[0] > 1024.0);

    // It falls to the kill height, loses its parts and dies.
    let fell = world.steps_until(600, World::is_dead);
    assert!(fell > 100, "{fell}");
    assert_eq!(world.character(), Some(first));
    assert!(world.child(first, "HumanoidRootPart").is_none());
    assert!(world.child(first, "Head").is_none());
    assert_eq!(world.get(world.humanoid(), "Health"), Value::Number(0.0));
    assert_eq!(
        world.printed(),
        ["added Player Workspace true", "health 0", "died 0 Dead"]
    );
    world.clear_output();

    // The respawn time later, to the step, a fresh character stands on the pad.
    let waited = world.steps_until(600, |world| world.character() != Some(first));
    assert_eq!(waited, RESPAWN_STEPS);
    assert_eq!(
        world.printed(),
        ["removing Player", "added Player Workspace true"]
    );
    assert!(world.model.borrow().is_destroyed(first).unwrap());
    on_the_pad(&world);
    world.steps(30);
    on_the_pad(&world);
    assert_eq!(world.state(), HumanoidState::Running);
    assert_eq!(world.get(world.humanoid(), "Health"), Value::Number(100.0));
}

#[test]
fn health_at_zero_kills_and_respawns() {
    let world = World::joined();
    world.run(WATCH);
    world.steps(10);
    world.clear_output();
    let first = world.character().unwrap();
    let humanoid = world.humanoid();
    world.run(r#"game:GetService("Players").LocalPlayer.Character.Humanoid.Health = 0"#);
    assert_eq!(world.steps_until(5, World::is_dead), 1);
    assert_eq!(world.printed(), ["health 0", "died 0 Dead"]);
    world.clear_output();

    // Its joints are gone and its parts drop through the floor.
    world.steps(60);
    let model = world.model.borrow();
    let joints = model.descendants(first).unwrap();
    assert!(!joints.iter().any(|id| model.is_a(*id, "Motor6D").unwrap()));
    drop(model);
    let head = world.child(first, "Head").unwrap();
    let head_y = world.cframe(head).position[1];
    assert!(head_y < 0.0, "{head_y}");
    // Dead stays dead.
    world.run(r#"game:GetService("Players").LocalPlayer.Character.Humanoid.Health = 50"#);
    world.steps(1);
    assert_eq!(world.get(humanoid, "Health"), Value::Number(0.0));
    assert_eq!(world.printed(), [] as [&str; 0]);

    world.steps(RESPAWN_STEPS - 62);
    assert_eq!(world.character(), Some(first));
    world.steps(1);
    assert_ne!(world.character(), Some(first));
    on_the_pad(&world);
    assert_eq!(
        world.printed(),
        ["removing Player", "added Player Workspace true"]
    );
}

#[test]
fn damage_and_the_dead_state_kill_too() {
    let world = World::joined();
    world.run(WATCH);
    world.steps(10);
    world.clear_output();
    world.run(
        r#"
        local humanoid = game:GetService("Players").LocalPlayer.Character.Humanoid
        humanoid:TakeDamage(30)
        print("now", humanoid.Health)
        humanoid.Health = 500
        "#,
    );
    world.steps(1);
    assert_eq!(world.get(world.humanoid(), "Health"), Value::Number(100.0));
    world.run(
        r#"
        local humanoid = game:GetService("Players").LocalPlayer.Character.Humanoid
        humanoid:TakeDamage(60)
        "#,
    );
    world.steps(1);
    world.run(
        r#"
        local humanoid = game:GetService("Players").LocalPlayer.Character.Humanoid
        humanoid:TakeDamage(1000)
        "#,
    );
    world.steps(1);
    assert_eq!(
        world.printed(),
        ["now 70", "health 40", "health 0", "died 0 Dead"]
    );

    let first = world.character().unwrap();
    world.steps(RESPAWN_STEPS);
    assert_ne!(world.character(), Some(first));
    world.clear_output();
    world.run(
        r#"
        local humanoid = game:GetService("Players").LocalPlayer.Character.Humanoid
        humanoid.BreakJointsOnDeath = false
        humanoid:ChangeState(Enum.HumanoidStateType.Dead)
        "#,
    );
    world.steps(2);
    assert_eq!(world.printed(), ["health 0", "died 0 Dead"]);
    // The joints were kept, though they no longer hold.
    let second = world.character().unwrap();
    let neck = world.child(world.child(second, "Head").unwrap(), "Neck");
    assert!(neck.is_some());
}

#[test]
fn a_death_that_is_not_the_classic_one_keeps_the_joints() {
    let world = World::joined();
    world.run(
        r#"
        local player = game:GetService("Players").LocalPlayer
        print(player.Character.Humanoid.BreakJointsOnDeath)
        game:GetService("StarterPlayer").ClassicDeath = false
        player:LoadCharacter()
        print(player.Character.Humanoid.BreakJointsOnDeath)
        player.Character.Humanoid.Health = 0
        "#,
    );
    world.steps(2);
    assert_eq!(world.printed(), ["true", "false"]);
    let body = world.character().unwrap();
    let neck = world.child(world.child(body, "Head").unwrap(), "Neck");
    assert!(neck.is_some());
}

#[test]
fn load_character_replaces_the_character_at_once() {
    let world = World::joined();
    world.run(WATCH);
    world.steps(10);
    world.clear_output();
    world.run(
        r#"
        local player = game:GetService("Players").LocalPlayer
        local old = player.Character
        old.HumanoidRootPart.CFrame = CFrame.new(50, 3, 50)
        player:LoadCharacter()
        print("replaced", player.Character ~= old, old.Parent, player.Character.Parent.Name)
        local at = player.Character.HumanoidRootPart.Position
        print("at", at.X, string.format("%.3f", at.Y), at.Z)
        "#,
    );
    // It is there at once, and the script goes on in the next step.
    assert!((world.position()[1] - 4.191).abs() < 1e-3);
    world.steps(1);
    assert_eq!(
        world.printed(),
        [
            "removing Player",
            "added Player Workspace true",
            "replaced true nil Workspace",
            "at 0 4.191 0"
        ]
    );
    world.steps(30);
    on_the_pad(&world);
    assert_eq!(world.state(), HumanoidState::Running);
}

#[test]
fn every_new_character_is_announced_and_nothing_leaks() {
    let world = World::joined();
    world.run(
        r#"
        local player = game:GetService("Players").LocalPlayer
        local count = 0
        player.CharacterAdded:Connect(function(character)
            count += 1
            print("character", count, character == player.Character)
        end)
        "#,
    );
    world.steps(30);
    let instances = world.instances();
    let bodies = world.bodies();
    let mut seen = vec![world.character().unwrap()];
    for round in 0..10 {
        // Half die where they stand, half fall off the world.
        if round % 2 == 0 {
            world.run(r#"game:GetService("Players").LocalPlayer.Character.Humanoid.Health = 0"#);
        } else {
            world.run(
                r#"game:GetService("Players").LocalPlayer.Character.HumanoidRootPart.CFrame = CFrame.new(0, -499, 2000)"#,
            );
        }
        let last = *seen.last().unwrap();
        world.steps_until(RESPAWN_STEPS + 30, |world| world.character() != Some(last));
        let character = world.character().unwrap();
        assert!(!seen.contains(&character));
        seen.push(character);
        world.steps(30);
        on_the_pad(&world);
        assert_eq!(world.instances(), instances, "round {round}");
        assert_eq!(world.bodies(), bodies, "round {round}");
    }
    let expected: Vec<String> = (1..=10).map(|n| format!("character {n} true")).collect();
    assert_eq!(world.printed(), expected);
}

#[test]
fn immediate_signals_respawn_the_same_way() {
    let mut place = crate::support::baseplate();
    let workspace = place.service("Workspace").unwrap();
    let immediate = place.class_db().enum_item("SignalBehavior", "Immediate");
    let immediate = Value::enum_item("SignalBehavior", immediate.unwrap().value);
    place.set(workspace, "SignalBehavior", immediate).unwrap();
    let world = World::over(place);
    world.join();
    world.run(WATCH);
    world.steps(10);
    world.clear_output();
    let first = world.character().unwrap();
    world.run(r#"game:GetService("Players").LocalPlayer.Character.Humanoid.Health = 0"#);
    world.steps(1);
    assert_eq!(world.printed(), ["health 0", "died 0 Dead"]);
    world.steps(RESPAWN_STEPS);
    assert_ne!(world.character(), Some(first));
    on_the_pad(&world);
}

#[test]
fn a_hurt_character_heals_by_a_hundredth_a_second_unless_a_script_does_it() {
    let world = World::joined();
    world.steps(10);
    world.run(r#"game.Players.LocalPlayer.Character.Humanoid.Health = 50"#);
    world.steps(60 * 5 + 5);
    assert_eq!(world.get(world.humanoid(), "Health"), Value::Number(55.0));
    world.run(
        r#"
        local script = Instance.new("Script")
        script.Name = "Health"
        script.Parent = game.Players.LocalPlayer.Character
        "#,
    );
    world.steps(120);
    assert_eq!(world.get(world.humanoid(), "Health"), Value::Number(55.0));
}

#[test]
fn a_neck_is_needed_and_death_can_be_turned_off() {
    let world = World::joined();
    world.steps(10);
    world.run(
        r#"
        local character = game.Players.LocalPlayer.Character
        character.Humanoid.RequiresNeck = false
        character.Head.Neck:Destroy()
        "#,
    );
    world.steps(5);
    assert!(!world.is_dead());
    world.run("game.Players.LocalPlayer.Character.Humanoid.RequiresNeck = true");
    world.steps(2);
    assert!(world.is_dead());

    let world = World::joined();
    world.steps(10);
    world.run(
        r#"
        local humanoid = game.Players.LocalPlayer.Character.Humanoid
        humanoid:SetStateEnabled(Enum.HumanoidStateType.Dead, false)
        humanoid.Health = 0
        "#,
    );
    world.steps(5);
    assert!(!world.is_dead());
    assert_eq!(world.get(world.humanoid(), "Health"), Value::Number(0.0));
}

#[test]
fn a_force_field_over_the_character_protects_it() {
    let world = World::joined();
    world.steps(10);
    world.run(
        r#"
        local humanoid = game.Players.LocalPlayer.Character.Humanoid
        local field = Instance.new("ForceField")
        field.Parent = humanoid.RootPart
        humanoid:TakeDamage(10)
        print(humanoid.Health)
        field:Destroy()
        humanoid:TakeDamage(10)
        print(humanoid.Health)
        "#,
    );
    assert_eq!(world.printed(), ["100", "90"]);
}
