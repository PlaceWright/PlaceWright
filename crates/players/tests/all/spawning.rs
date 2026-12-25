//! Where a character spawns and what it is built from.

use crate::support::{spawn_location, World};
use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};

/// Loads the character `times` times and returns the X of each spawn.
fn spawn_xs(world: &World, times: usize) -> Vec<i32> {
    let mut xs = Vec::new();
    for _ in 0..times {
        world.run(r#"game:GetService("Players").LocalPlayer:LoadCharacter()"#);
        xs.push(world.position()[0].round() as i32);
    }
    xs
}

#[test]
fn one_of_several_spawns_is_chosen_by_the_hosts_random_numbers() {
    let mut place = crate::support::bare_place();
    for (index, x) in [100.0, 200.0, 300.0].into_iter().enumerate() {
        spawn_location(&mut place, &format!("Spawn{index}"), [x, 0.5, 0.0]);
    }
    let world = World::over(place);
    let mut next = 0;
    world.runtime.set_spawn_random(move || {
        next += 1;
        [2, 0, 1, 1, 5][next - 1]
    });
    world.join();
    assert_eq!(world.position()[0], 300.0);
    assert_eq!(spawn_xs(&world, 4), [100, 200, 200, 300]);

    // Without the host's numbers the choices are a fixed sequence that uses them all.
    let sequence = |_| {
        let mut place = crate::support::bare_place();
        for (index, x) in [100.0, 200.0, 300.0].into_iter().enumerate() {
            spawn_location(&mut place, &format!("Spawn{index}"), [x, 0.5, 0.0]);
        }
        let world = World::over(place);
        world.join();
        spawn_xs(&world, 30)
    };
    let (first, second) = (sequence(1), sequence(2));
    assert_eq!(first, second);
    for x in [100, 200, 300] {
        assert!(first.contains(&x), "{first:?}");
    }
}

#[test]
fn a_spawn_must_be_enabled_and_open_to_the_player() {
    let mut place = crate::support::bare_place();
    let off = spawn_location(&mut place, "Off", [100.0, 0.5, 0.0]);
    place.set(off, "Enabled", Value::Bool(false)).unwrap();
    let team = spawn_location(&mut place, "Team", [200.0, 0.5, 0.0]);
    place.set(team, "Neutral", Value::Bool(false)).unwrap();
    spawn_location(&mut place, "Open", [300.0, 0.5, 0.0]);
    let world = World::over(place);
    world.join();
    assert_eq!(spawn_xs(&world, 20), [300; 20]);

    // `RespawnLocation` names a spawn of the player's own choosing, if it is open.
    world.run(r#"game:GetService("Players").LocalPlayer.RespawnLocation = workspace.Off"#);
    assert_eq!(spawn_xs(&world, 3), [100; 3]);
    world.run(r#"game:GetService("Players").LocalPlayer.RespawnLocation = workspace.Team"#);
    assert_eq!(spawn_xs(&world, 3), [300; 3]);
}

#[test]
fn a_place_with_no_spawn_spawns_at_the_origin() {
    let world = World::over(crate::support::bare_place());
    world.join();
    // The hip height is 2.191 and the root part is 2 tall.
    let [x, y, z] = world.position();
    assert!(x == 0.0 && z == 0.0 && (y - 3.191).abs() < 1e-5, "{y}");
    world.steps(30);
    assert!((world.position()[1] - 3.191).abs() < 0.01);
}

#[test]
fn the_character_faces_the_way_the_spawn_faces_and_stands_on_its_top() {
    let mut place = crate::support::bare_place();
    let pad = spawn_location(&mut place, "Pad", [0.0, 0.0, 0.0]);
    // Turned a quarter turn about the vertical and raised: 12 by 4 by 12.
    let turned = CFrame::from_orientation([0.0, 90.0, 0.0]).with_position([40.0, 10.0, 0.0]);
    place.set(pad, "CFrame", Value::CFrame(turned)).unwrap();
    place
        .set(pad, "Size", Value::Vector3([12.0, 4.0, 12.0]))
        .unwrap();
    let world = World::over(place);
    world.join();
    let at = world.cframe(world.root());
    let [x, y, z] = at.position;
    assert!(x == 40.0 && z == 0.0 && (y - 15.191).abs() < 1e-5, "{y}");
    let (look, wanted) = (at.look_vector(), turned.look_vector());
    for axis in 0..3 {
        assert!(
            (look[axis] - wanted[axis]).abs() < 1e-5,
            "{look:?} {wanted:?}"
        );
    }
    world.steps(30);
    assert!((world.position()[1] - 15.191).abs() < 0.01);
}

#[test]
fn a_spawn_with_a_duration_gives_a_force_field_for_that_long() {
    let mut place = crate::support::bare_place();
    let pad = spawn_location(&mut place, "Pad", [0.0, 0.5, 0.0]);
    place.set(pad, "Duration", Value::Int(2)).unwrap();
    let world = World::over(place);
    world.join();
    let character = world.character().unwrap();
    assert!(world.child(character, "ForceField").is_some());
    world.run(
        r#"
        local humanoid = game:GetService("Players").LocalPlayer.Character.Humanoid
        humanoid:TakeDamage(40)
        print("shielded", humanoid.Health)
        "#,
    );
    world.steps(119);
    assert!(world.child(character, "ForceField").is_some());
    world.steps(1);
    assert!(world.child(character, "ForceField").is_none());
    world.run(
        r#"
        local humanoid = game:GetService("Players").LocalPlayer.Character.Humanoid
        humanoid:TakeDamage(40)
        print("open", humanoid.Health)
        "#,
    );
    assert_eq!(world.printed(), ["shielded 100", "open 60"]);
}

#[test]
fn without_auto_loading_a_script_loads_and_reloads_the_character() {
    let mut place = crate::support::baseplate();
    let players = place.service("Players").unwrap();
    let no = Value::Bool(false);
    place.set(players, "CharacterAutoLoads", no).unwrap();
    let world = World::over(place);
    world.join();
    assert_eq!(world.character(), None);
    world.steps(10);
    world.run(r#"game:GetService("Players").LocalPlayer:LoadCharacterAsync()"#);
    let first = world.character().unwrap();
    world.run(r#"game:GetService("Players").LocalPlayer.Character.Humanoid.Health = 0"#);
    world.steps(600);
    assert!(world.is_dead());
    assert_eq!(world.character(), Some(first));
}

/// A `Humanoid` and a root part in a model named `StarterCharacter`.
fn starter_character(place: &mut placewright_core::DataModel) -> InstanceId {
    let starter = place.create_service("StarterPlayer").unwrap();
    let custom = place.create("Model").unwrap();
    place
        .set(custom, "Name", Value::string("StarterCharacter"))
        .unwrap();
    let root = place.create("Part").unwrap();
    place
        .set(root, "Name", Value::string("HumanoidRootPart"))
        .unwrap();
    place
        .set(root, "Size", Value::Vector3([2.0, 4.0, 2.0]))
        .unwrap();
    place.set_parent(root, Some(custom)).unwrap();
    place
        .set(custom, "PrimaryPart", Value::Instance(Some(root)))
        .unwrap();
    let humanoid = place.create("Humanoid").unwrap();
    place
        .set(humanoid, "HipHeight", Value::Number(1.0))
        .unwrap();
    place
        .set(humanoid, "WalkSpeed", Value::Number(30.0))
        .unwrap();
    place.set_parent(humanoid, Some(custom)).unwrap();
    place.set_parent(custom, Some(starter)).unwrap();
    custom
}

#[test]
fn a_starter_character_replaces_the_default_rig() {
    let mut place = crate::support::baseplate();
    let custom = starter_character(&mut place);
    let world = World::over(place);
    world.join();
    let character = world.character().unwrap();
    assert_ne!(character, custom);
    assert_eq!(world.get(character, "Name"), Value::string("Player"));
    assert!(world.child(character, "Head").is_none());
    // The copy's references point into the copy.
    assert_eq!(
        world.get(character, "PrimaryPart"),
        Value::Instance(Some(world.root()))
    );
    assert_eq!(
        world.get(world.humanoid(), "WalkSpeed"),
        Value::Number(30.0)
    );
    // The pad's top is at 1; the hip height is 1 and the root part 4 tall.
    assert_eq!(world.position(), [0.0, 4.0, 0.0]);
    world.steps(30);
    assert!((world.position()[1] - 4.0).abs() < 0.01);
    // The original is still there for the next spawn.
    world.run(r#"game:GetService("Players").LocalPlayer:LoadCharacter()"#);
    assert!(world.child(world.character().unwrap(), "Head").is_none());
}

/// What a `StarterCharacter` has welded on stays where it is held, however far from the
/// spawn and whichever way the model stands.
#[test]
fn a_starter_character_keeps_what_is_welded_to_it() {
    let mut place = crate::support::baseplate();
    let custom = starter_character(&mut place);
    let root = place.find_first_child(custom, "HumanoidRootPart").unwrap();
    let from = CFrame {
        position: [50.0, 9.0, -20.0],
        rotation: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
    };
    let offset = CFrame::from_position([0.5, 1.0, 1.5]);
    let pack = place.create("Part").unwrap();
    let weld = place.create("WeldConstraint").unwrap();
    for (id, name, value) in [
        (root.unwrap(), "CFrame", Value::CFrame(from)),
        (pack, "Name", Value::string("Pack")),
        (pack, "CFrame", Value::CFrame(from.times(&offset))),
        (weld, "Part0", Value::Instance(root)),
        (weld, "Part1", Value::Instance(Some(pack))),
    ] {
        place.set(id, name, value).unwrap();
    }
    place.set_parent(weld, Some(pack)).unwrap();
    place.set_parent(pack, Some(custom)).unwrap();
    let world = World::over(place);
    world.join();
    world.steps(30);
    let pack = world.child(world.character().unwrap(), "Pack").unwrap();
    let wanted = world.cframe(world.root()).times(&offset).position;
    let now = world.cframe(pack).position;
    let off = [0, 1, 2].map(|axis| (now[axis] - wanted[axis]).abs());
    assert!(off.iter().all(|off| *off < 0.01), "{off:?}");
    assert!(world.position()[0].abs() < 1.0, "{:?}", world.position());
}

#[test]
fn a_starter_humanoid_replaces_the_rigs_humanoid() {
    let mut place = crate::support::baseplate();
    let starter = place.create_service("StarterPlayer").unwrap();
    let humanoid = place.create("Humanoid").unwrap();
    place
        .set(humanoid, "Name", Value::string("StarterHumanoid"))
        .unwrap();
    place
        .set(humanoid, "WalkSpeed", Value::Number(24.0))
        .unwrap();
    place
        .set(humanoid, "MaxHealth", Value::Number(250.0))
        .unwrap();
    place.set_parent(humanoid, Some(starter)).unwrap();
    let world = World::over(place);
    world.join();
    let character = world.character().unwrap();
    let humanoid = world.humanoid();
    assert_eq!(world.get(humanoid, "Name"), Value::string("Humanoid"));
    assert_eq!(world.get(humanoid, "WalkSpeed"), Value::Number(24.0));
    assert_eq!(world.get(humanoid, "Health"), Value::Number(250.0));
    // What belongs to the rig is kept.
    let hip_height = Value::Number(f64::from(2.191f32));
    assert_eq!(world.get(humanoid, "HipHeight"), hip_height);
    assert!(world.child(humanoid, "Animator").is_some());
    let model = world.model.borrow();
    let humanoids = model.children(character).unwrap();
    let count = humanoids
        .iter()
        .filter(|id| model.is_a(**id, "Humanoid").unwrap());
    assert_eq!(count.count(), 1);
    drop(model);
    world.steps(30);
    assert!((world.position()[1] - 4.191).abs() < 0.01);
}

#[test]
fn a_player_who_leaves_takes_the_character_along() {
    let world = World::joined();
    world.run(
        r#"
        local players = game:GetService("Players")
        players.PlayerRemoving:Connect(function(player)
            print("leaving", player.Name)
        end)
        "#,
    );
    let (player, character) = (world.player(), world.character().unwrap());
    let mut server = placewright_players::Server::new();
    // A server of its own can remove only a player it added.
    server.player_leaving(&mut world.model.borrow_mut(), player, Value::Nil);
    server.remove_player(&mut world.model.borrow_mut(), player);
    assert!(!world.model.borrow().is_destroyed(character).unwrap());
    let other = placewright_players::User {
        name: "Guest".to_owned(),
        display_name: "A guest".to_owned(),
        user_id: 2,
    };
    let guest = {
        let mut model = world.model.borrow_mut();
        let guest = server.add_player(&mut model, &other, false).unwrap();
        server.load_first_character(&mut model, guest).unwrap();
        guest
    };
    world.run(
        r#"
        local players = game:GetService("Players")
        print(#players:GetPlayers(), players.LocalPlayer.Name, workspace.Guest.Humanoid.DisplayName)
        "#,
    );
    server.player_leaving(&mut world.model.borrow_mut(), guest, Value::Nil);
    server.remove_player(&mut world.model.borrow_mut(), guest);
    world.steps(1);
    assert_eq!(world.printed(), ["2 Player A guest", "leaving Guest"]);
    assert!(world.model.borrow().is_destroyed(guest).unwrap());
    assert!(world
        .child(world.model.borrow().service("Workspace").unwrap(), "Guest")
        .is_none());
}

/// An R6 body stands on its legs, which its hip height leaves out.
#[test]
fn an_r6_starter_character_is_placed_on_its_feet_and_walks() {
    let world = World::over(crate::support::baseplate());
    world.run(
        r#"
        local described = Instance.new("HumanoidDescription")
        local rig = Enum.HumanoidRigType.R6
        local body = game.Players:CreateHumanoidModelFromDescriptionAsync(described, rig)
        body.Name = "StarterCharacter"
        body.Parent = game:GetService("StarterPlayer")
        "#,
    );
    world.join();
    // The pad's top is at 1, the legs are 2 tall and the root part's middle is 1 above.
    assert!((world.position()[1] - 4.0).abs() < 0.01);
    world.steps(30);
    assert!((world.position()[1] - 4.0).abs() < 0.05);
    let foot = world.child(world.character().unwrap(), "Left Leg").unwrap();
    assert!((world.cframe(foot).position[1] - 2.0).abs() < 0.05);
    world.run("game.Players.LocalPlayer.Character.Humanoid:MoveTo(Vector3.new(0, 0, -12))");
    world.steps(90);
    let [x, y, z] = world.position();
    assert!(
        x.abs() < 0.5 && (y - 3.0).abs() < 1.1 && (z + 12.0).abs() < 1.5,
        "{x} {y} {z}"
    );
}

/// `LoadCharacter` yields: the thread goes on once the listeners of what it fired have
/// run, in the order the reference gives.
#[test]
fn loading_a_character_yields_until_its_signals_are_told() {
    let world = World::over(crate::support::baseplate());
    world.join();
    world.steps(2);
    world.run(
        r#"
        local player = game:GetService("Players").LocalPlayer
        local old = player.Character
        player.CharacterRemoving:Connect(function(gone) print("removing", gone == old) end)
        player.CharacterAdded:Connect(function(new) print("added", player.Character == new) end)
        player:GetPropertyChangedSignal("Character"):Connect(function() print("changed") end)
        player.CharacterAppearanceLoaded:Connect(function(new) print("loaded", new.Parent) end)
        local look = Instance.new("HumanoidDescription")
        for name, load in {
            function() player:LoadCharacterAsync() end,
            function() player:LoadCharacterWithHumanoidDescriptionAsync(look) end,
        } do
            local thread = task.spawn(function()
                load()
                print("back", player.Character ~= old)
            end)
            print(coroutine.status(thread))
            task.wait()
            old = player.Character
        end
        "#,
    );
    world.steps(4);
    let once = [
        "suspended",
        "removing true",
        "added true",
        "changed",
        "loaded Workspace",
        "back true",
    ];
    assert_eq!(world.printed(), [once, once].concat());
}
