//! The default scripts that show tools and names, and the tracks of sitting, climbing
//! and holding.

mod support;

use placewright_script::{InputEvent, Key, MouseButton};
use placewright_starter::defaults::Wanted;
use support::{place, World};

const TOOLS: &str = r#"
for _, name in { "Sword", "Torch" } do
    local tool = Instance.new("Tool")
    tool.Name = name
    local handle = Instance.new("Part")
    handle.Name, handle.Size = "Handle", Vector3.new(1, 1, 4)
    handle.Parent = tool
    tool.Parent = game.Players.LocalPlayer.Backpack
    tool.Activated:Connect(function() print("used", tool) end)
    tool.Deactivated:Connect(function() print("done", tool) end)
end
"#;

fn press(world: &World, key: Key) {
    world.key(key, true);
    world.frames(2);
    world.key(key, false);
    world.frames(2);
}

#[test]
fn the_number_keys_the_mouse_and_backspace_work_the_tools() {
    let world = World::new();
    world.frames(30);
    world.eval(TOOLS);
    world.frames(2);
    let held = || {
        let found =
            world.eval("print(game.Players.LocalPlayer.Character:FindFirstChildOfClass('Tool'))");
        found[0].clone()
    };
    let slots = world.eval(
        r#"
        local gui = game.Players.LocalPlayer.PlayerGui.DefaultTools
        for _, slot in gui:GetChildren() do print(slot.Text, slot.Visible) end
        "#,
    );
    assert_eq!(slots, ["Sword true", "Torch true"]);
    press(&world, Key::One);
    assert_eq!(held(), "Sword");
    world.frames(20);
    assert_eq!(world.playing(), ["idle", "toolnone"]);
    press(&world, Key::Two);
    assert_eq!(held(), "Torch");
    world.clear_output();
    world.push(InputEvent::MouseButtonDown(MouseButton::Left));
    world.frames(1);
    world.push(InputEvent::MouseButtonUp(MouseButton::Left));
    world.frames(1);
    assert_eq!(world.printed(), ["used Torch", "done Torch"]);
    press(&world, Key::Two);
    assert_eq!(held(), "nil");
    press(&world, Key::One);
    press(&world, Key::Backspace);
    assert_eq!(held(), "nil");
    assert_eq!(
        world.eval("print(workspace.Sword.Handle.Position.Y > 0)"),
        ["true"]
    );
}

#[test]
fn it_shows_that_it_sits_and_climbs() {
    let world = World::new();
    world.frames(30);
    world.eval("game.Players.LocalPlayer.Character.Humanoid.Sit = true");
    world.frames(30);
    assert_eq!(world.playing(), ["idle", "sit"]);
    world.key(Key::Space, true);
    world.frames(3);
    world.key(Key::Space, false);
    world.frames(60);
    assert_eq!(world.playing(), ["idle"]);

    world.eval(
        r#"
        local truss = Instance.new("TrussPart")
        truss.Anchored, truss.Size, truss.Position = true, Vector3.new(2, 40, 2), Vector3.new(0, 20, -8)
        truss.Parent = workspace
        "#,
    );
    world.key(Key::W, true);
    world.frames(60);
    assert_eq!(world.playing(), ["climb", "idle"]);
}

#[test]
fn a_name_is_shown_over_another_character_within_its_distance() {
    let world = World::over(place(), Wanted::ALL);
    world.frames(5);
    world.eval(
        r#"
        local npc = Instance.new("Model")
        npc.Name = "Guard"
        for _, name in { "HumanoidRootPart", "Head" } do
            local part = Instance.new("Part")
            part.Name, part.Anchored = name, true
            part.Position = Vector3.new(0, if name == "Head" then 6 else 4, -20)
            part.Parent = npc
        end
        local humanoid = Instance.new("Humanoid")
        humanoid.RequiresNeck = false
        humanoid.Parent = npc
        npc.Parent = workspace
        "#,
    );
    let shown = || {
        world.frames(10);
        world.eval(
            r#"
            local sign = game.Players.LocalPlayer.PlayerGui:FindFirstChild("DefaultName")
            print(sign and sign.Enabled and sign.Label.Visible and sign.Label.Text, sign and sign.Health.Visible)
            "#,
        )
    };
    assert_eq!(shown(), ["Guard false"]);
    world.eval("workspace.Guard.Humanoid.DisplayName = 'Watchman'");
    world.eval("workspace.Guard.Humanoid.Health = 40");
    assert_eq!(shown(), ["Watchman true"]);
    // The viewer's own distance counts, unless the one looked at says its own does.
    world.eval("game.Players.LocalPlayer.Character.Humanoid.NameDisplayDistance = 5");
    assert_eq!(shown(), ["false true"]);
    world.eval(
        "workspace.Guard.Humanoid.DisplayDistanceType = Enum.HumanoidDisplayDistanceType.Subject",
    );
    assert_eq!(shown(), ["Watchman true"]);
    world.eval(
        "workspace.Guard.Humanoid.DisplayDistanceType = Enum.HumanoidDisplayDistanceType.None",
    );
    assert_eq!(shown(), ["false true"]);
}

#[test]
fn a_humanoid_tells_of_its_animations_and_loads_them_as_its_animator_does() {
    let world = World::new();
    world.frames(30);
    let printed = world.eval(
        r#"
        local humanoid = game.Players.LocalPlayer.Character.Humanoid
        humanoid.AnimationPlayed:Connect(function(track) print("played", track.Animation.Name) end)
        local wave = Instance.new("Animation")
        wave.Name, wave.AnimationId = "hello", "placewright://animations/wave"
        local track = humanoid:LoadAnimation(wave)
        track:Play()
        print(table.find(humanoid:GetPlayingAnimationTracks(), track) ~= nil)
        print(track.Parent, humanoid.Animator:GetTrackByAnimationId(wave.AnimationId) == track)
        "#,
    );
    assert_eq!(printed, ["true", "nil true", "played hello"]);
}

#[test]
fn a_character_of_six_parts_walks_and_jumps_with_clips_of_its_own() {
    let mut model = place();
    let starter = model.service("StarterPlayer").unwrap();
    let rig = placewright_rig::bundled::classic_rig().unwrap();
    let character = rig.build(&mut model).unwrap();
    let name = placewright_core::Value::string("StarterCharacter");
    model.set(character, "Name", name).unwrap();
    model.set_parent(character, Some(starter)).unwrap();
    let world = World::over(model, Wanted::ALL);
    world.frames(30);
    assert_eq!(world.playing(), ["idle"]);
    let legs = r#"
        local character = game.Players.LocalPlayer.Character
        local root = character.HumanoidRootPart.CFrame
        local ids = {}
        for _, track in character.Humanoid:GetPlayingAnimationTracks() do
            table.insert(ids, track.Animation.AnimationId)
        end
        table.sort(ids)
        print(table.concat(ids, " "))
        print(root:ToObjectSpace(character["Left Leg"].CFrame).Position.Z)
        print(root:ToObjectSpace(character["Right Leg"].CFrame).Position.Z)
    "#;
    world.key(Key::W, true);
    world.frames(40);
    let mut furthest: f64 = 0.0;
    for _ in 0..30 {
        world.frames(1);
        let now = world.eval(legs);
        assert_eq!(
            now[0],
            "placewright://animations/classic/idle placewright://animations/classic/walk"
        );
        let [left, right] = [&now[1], &now[2]].map(|z| z.parse::<f64>().unwrap());
        furthest = furthest.max((left - right).abs());
    }
    assert!(furthest > 0.5, "the legs swing only {furthest} apart");
    world.key(Key::Space, true);
    world.frames(5);
    assert!(world.playing().contains(&"jump".to_owned()));
}

/// Puts on a character a face, a hat with an image on it, and a tool in the hand.
const DRESSED: &str = r#"
    local character = game.Players.LocalPlayer.Character
    local function made(class, name, parent)
        local new = Instance.new(class)
        new.Name, new.Parent = name, parent
        return new
    end
    made("Decal", "TestFace", character.Head)
    local hat = made("Accessory", "TestHat", character)
    local handle = made("MeshPart", "Handle", hat)
    made("Texture", "Band", handle)
    made("Decal", "Mark", made("Part", "Handle", made("Tool", "TestTool", character)))
"#;

/// How hidden the character's parts and images are, and those of the tool: one number of
/// each if they are all alike.
const FADES: &str = r#"
    local fades = { {}, {} }
    for _, drawn in game.Players.LocalPlayer.Character:GetDescendants() do
        if drawn:IsA("BasePart") or drawn:IsA("Decal") then
            local held = drawn:FindFirstAncestorOfClass("Tool") ~= nil
            fades[if held then 2 else 1][drawn.LocalTransparencyModifier or 0] = true
        end
    end
    for _, found in fades do
        for value in found do print(value) end
    end
"#;

#[test]
fn a_character_of_any_rig_fades_as_the_camera_closes_in_and_the_tool_it_holds_does_not() {
    use placewright_rig::bundled::{classic_rig, default_rig};
    // As it comes, and as a place's own: of six parts, and one with parts of no rig.
    let own = |rig: placewright_rig::Rig, more: bool| {
        let mut model = place();
        let starter = model.service("StarterPlayer").unwrap();
        let character = rig.build(&mut model).unwrap();
        let name = placewright_core::Value::string("StarterCharacter");
        model.set(character, "Name", name).unwrap();
        model.set_parent(character, Some(starter)).unwrap();
        if more {
            let head = model.find_first_child(character, "Head").unwrap().unwrap();
            for class in ["MeshPart", "WedgePart"] {
                let part = model.create(class).unwrap();
                model.set_parent(part, Some(head)).unwrap();
            }
        }
        World::over(model, Wanted::ALL)
    };
    let worlds = [
        World::new(),
        own(classic_rig().unwrap(), false),
        own(default_rig().unwrap(), true),
    ];
    for world in worlds {
        world.frames(30);
        world.eval(DRESSED);
        for (distance, wanted) in [
            (12.0, 0.0),
            (2.6, 0.0),
            (2.25, 0.25),
            (2.0, 0.5),
            (1.75, 0.75),
            (1.5, 1.0),
            (0.5, 1.0),
            (6.0, 0.0),
        ] {
            world.eval(&format!(
                "local player = game.Players.LocalPlayer
                player.CameraMinZoomDistance = 0.5
                player.CameraMaxZoomDistance = {distance}
                player.CameraMinZoomDistance = {distance}"
            ));
            world.frames(120);
            let at = world.camera_distance();
            assert!((at - distance).abs() < 0.05, "{at} for {distance}");
            let fades = world.eval(FADES);
            let [body, tool] = &fades[..] else {
                panic!("not all alike at {distance}: {fades:?}");
            };
            let body: f32 = body.parse().unwrap();
            assert!((body - wanted).abs() < 0.03, "{body} at {distance}");
            assert_eq!(tool, "0", "at {distance}");
        }
    }
}
