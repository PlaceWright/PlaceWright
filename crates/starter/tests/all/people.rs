//! The default scripts that show tools and names, and the tracks of sitting, climbing
//! and holding.

use crate::support::{place, World};
use placewright_script::{InputEvent, Key, MouseButton};
use placewright_starter::defaults::Wanted;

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
        local gui = game.CoreGui.DefaultTools
        for _, slot in gui.Bar:GetChildren() do
            if slot.Visible then print(slot.Number.Text, slot.Title.Text) end
        end
        "#,
    );
    assert_eq!(slots, ["1 Sword", "2 Torch"]);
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

/// A game may want the arm that holds a thing to swing as it walks. It knows the pose of a
/// held tool by where its `Animation` is, and stops it as it starts.
#[test]
fn a_game_finds_the_pose_of_a_held_tool_in_the_animate_script_and_stops_it() {
    let world = World::new();
    world.frames(30);
    world.eval(
        r#"
        local character = game.Players.LocalPlayer.Character
        character.Humanoid.Animator.AnimationPlayed:Connect(function(track)
            local pose = character.Animate:FindFirstChild("toolnone")
            if pose and track.Animation:IsDescendantOf(pose) then track:Stop(0) end
        end)
        -- A thing with no handle of its own, held by a clear one.
        local tool = Instance.new("Tool")
        local handle = Instance.new("Part")
        handle.Name, handle.Transparency, handle.Massless = "Handle", 1, true
        handle.CanCollide, handle.Parent = false, tool
        local fruit = Instance.new("Part")
        fruit.Name, fruit.Shape, fruit.Size = "Fruit", Enum.PartType.Ball, Vector3.new(0.5, 0.5, 0.5)
        fruit.CanCollide, fruit.Massless, fruit.Parent = false, true, tool
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = handle, fruit, fruit
        tool.Parent = character
        "#,
    );
    world.frames(30);
    assert_eq!(world.playing(), ["idle"]);
    let hangs = world.eval(
        r#"
        local character = game.Players.LocalPlayer.Character
        local arm, hand = character.RightUpperArm.Position, character.RightHand.Position
        print(character.RightHand.RightGrip.Part1, hand.Y < arm.Y - 1)
        "#,
    );
    assert_eq!(hangs, ["Handle true"]);
}

#[test]
fn a_game_puts_other_animations_in_the_animate_script() {
    let world = World::new();
    world.frames(30);
    let playing = || {
        let mut ids = world.eval(
            r#"
            for _, track in game.Players.LocalPlayer.Character.Humanoid:GetPlayingAnimationTracks() do
                if track.IsPlaying then print((string.gsub(track.Animation.AnimationId, ".*/", ""))) end
            end
            "#,
        );
        ids.sort();
        ids
    };
    world.key(Key::W, true);
    world.frames(30);
    assert_eq!(playing(), ["idle", "walk"]);
    // What plays gives way at once.
    let put = |path: &str, clip: &str| {
        world.eval(&format!(
            "game.Players.LocalPlayer.Character.Animate.{path}.AnimationId =
                'placewright://animations/{clip}'"
        ));
        world.frames(10);
    };
    put("run.RunAnim", "climb");
    assert_eq!(playing(), ["climb", "idle"]);
    assert_eq!(world.playing(), ["idle", "run"]);
    world.eval("game.Players.LocalPlayer.Character.Humanoid.WalkSpeed = 6");
    world.frames(30);
    assert_eq!(world.playing(), ["idle", "walk"]);
    put("walk.WalkAnim", "swim");
    assert_eq!(playing(), ["idle", "swim"]);
    world.key(Key::W, false);
    world.frames(30);
    put("idle.Animation1", "sit");
    put("idle.Animation2", "sit");
    assert_eq!(playing(), ["sit"]);
}

#[test]
fn a_place_in_the_row_keeps_its_number_and_the_panel_holds_the_rest() {
    let world = World::new();
    world.frames(30);
    world.eval(
        r#"
        for at = 1, 13 do
            local tool = Instance.new("Tool")
            tool.Name, tool.RequiresHandle = "T" .. at, false
            tool.Parent = game.Players.LocalPlayer.Backpack
        end
        "#,
    );
    let shown = |of: &str| {
        world.frames(3);
        world
            .eval(&format!(
                "local gui = game.CoreGui.DefaultTools
                local texts = {{}}
                for _, slot in gui.{of}:GetChildren() do
                    if slot.Visible then table.insert(texts, slot.Title.Text) end
                end
                print(gui.Panel.Visible, table.concat(texts, ' '))"
            ))
            .remove(0)
    };
    assert_eq!(shown("Bar"), "false T1 T2 T3 T4 T5 T6 T7 T8 T9 T10");
    press(&world, Key::Backquote);
    assert_eq!(shown("Panel.List"), "true T11 T12 T13");

    // One is dragged over another, and the two change places.
    let middle = |of: &str| -> [f32; 2] {
        let at = world.eval(&format!(
            "local slot = game.CoreGui.DefaultTools.{of}
            local at = slot.AbsolutePosition + slot.AbsoluteSize / 2
            print(at.X) print(at.Y + 58)"
        ));
        [at[0].parse().unwrap(), at[1].parse().unwrap()]
    };
    let (from, to) = (middle("Panel.List.Spare2"), middle("Bar['4']"));
    let go = |at: [f32; 2]| {
        world.push(InputEvent::MouseMove {
            position: at,
            delta: [1.0, 0.0],
        });
        world.frames(1);
    };
    go(from);
    world.push(InputEvent::MouseButtonDown(MouseButton::Left));
    world.frames(1);
    go([to[0], to[1] - 30.0]);
    go(to);
    world.push(InputEvent::MouseButtonUp(MouseButton::Left));
    assert_eq!(shown("Bar"), "true T1 T2 T3 T12 T5 T6 T7 T8 T9 T10");
    assert_eq!(shown("Panel.List"), "true T11 T4 T13");
    let held = "print(game.Players.LocalPlayer.Character:FindFirstChildOfClass('Tool'))";
    assert_eq!(world.eval(held), ["nil"], "a drag is no click");

    world.eval("game.CoreGui.DefaultTools.Panel.Search.Text = 't1'");
    assert_eq!(shown("Panel.List"), "true T11 T13");
    press(&world, Key::Backquote);
    for name in ["T2", "T11", "T4", "T13"] {
        world.eval(&format!(
            "game.Players.LocalPlayer.Backpack.{name}:Destroy()"
        ));
    }
    assert_eq!(shown("Bar"), "false T1 T3 T12 T5 T6 T7 T8 T9 T10");
    press(&world, Key::Three);
    assert_eq!(world.eval(held), ["T3"]);
}

#[test]
fn a_click_with_a_tool_in_the_hand_is_noted_and_its_tip_is_shown_under_the_mouse() {
    let world = World::new();
    world.frames(30);
    world.eval(TOOLS);
    world.eval("game.Players.LocalPlayer.Backpack.Sword.ToolTip = 'Cuts'");
    world.frames(2);
    let click = || {
        world.push(InputEvent::MouseButtonDown(MouseButton::Left));
        world.push(InputEvent::MouseButtonUp(MouseButton::Left));
        world.frames(1);
        world.eval(
            r#"
            local player = game.Players.LocalPlayer
            local at = player.Character.Humanoid.TargetPoint
            print(at == Vector3.zero, (at - player:GetMouse().Hit.Position).Magnitude < 0.5)
            "#,
        )
    };
    world.mouse([0.0; 2]);
    world.frames(1);
    assert_eq!(click(), ["true false"], "with nothing in the hand");
    press(&world, Key::One);
    assert_eq!(click(), ["false true"]);

    let tip = || {
        world.frames(2);
        world.eval(
            r#"
            local slots = game.CoreGui.DefaultTools.Bar
            print(slots["1"].Tip.Visible and slots["1"].Tip.Text, slots["2"].Tip.Visible)
            "#,
        )
    };
    let over = |x: f32| {
        world.push(InputEvent::MouseMove {
            position: [x, 680.0],
            delta: [1.0, 0.0],
        });
    };
    assert_eq!(tip(), ["false false"]);
    over(610.0);
    assert_eq!(tip(), ["Cuts false"]);
    // The other says nothing of itself.
    over(675.0);
    assert_eq!(tip(), ["false false"]);
}

#[test]
fn the_speed_of_the_vehicle_it_drives_is_shown() {
    let world = World::new();
    world.frames(30);
    let shown = || {
        world.frames(5);
        world.eval(
            r#"
            local gui = game.CoreGui:FindFirstChild("DefaultSpeed")
            print(gui and gui.Enabled, gui and gui.Back.Speed.Text, gui and gui.Back.Panel.Track.Lit.Size.X.Scale)
            "#,
        )
    };
    assert_eq!(shown(), ["nil nil nil"]);
    world.eval(
        r#"
        workspace.Gravity = 0
        local seat = Instance.new("VehicleSeat")
        seat.Name, seat.MaxSpeed = "Cart", 40
        seat.Position = Vector3.new(0, 30, 0)
        seat.CanCollide = false
        seat.Parent = workspace
        seat:Sit(game.Players.LocalPlayer.Character.Humanoid)
        seat.AssemblyLinearVelocity = Vector3.new(0, 0, -20)
        "#,
    );
    assert_eq!(shown(), ["true 20 0.5"]);
    world.eval("workspace.Cart.HeadsUpDisplay = false");
    assert_eq!(shown(), ["false 20 0.5"]);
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
            local sign = game.CoreGui:FindFirstChild("DefaultName")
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
    assert_eq!(printed, ["played hello", "true", "nil true"]);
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
    // What is put there by the name a body of fifteen parts has it by is its own for six.
    world.eval(
        "game.Players.LocalPlayer.Character.Animate.sit.SitAnim.AnimationId =
            'placewright://animations/dance'",
    );
    world.frames(1);
    let fits = "print(game.Players.LocalPlayer.Character.Animate.sit.SitAnim.AnimationId)";
    assert_eq!(world.eval(fits), ["placewright://animations/classic/dance"]);
    world.key(Key::Space, true);
    world.frames(5);
    assert!(world.playing().contains(&"jump".to_owned()));
}

/// A clip of a second that takes one control of a face from a number to another.
fn face_clip(control: &str, from: f64, to: f64) -> placewright_rig::Clip {
    let mut clip = placewright_rig::Clip::empty(control);
    clip.looped = true;
    clip.length = 1.0;
    let channel = |value: f64, time: f64| placewright_rig::NumberKey {
        time,
        value,
        easing: placewright_rig::Easing::default(),
    };
    clip.add_number(control, channel(from, 0.0));
    clip.add_number(control, channel(to, 1.0));
    clip
}

#[test]
fn a_face_wears_the_mood_its_description_names_under_other_animations() {
    let world = World::new();
    world.frames(10);
    let runtime = &world.runtime;
    runtime.add_animation("rbxassetid://71", face_clip("JawDrop", 0.2, 0.8));
    runtime.add_animation("rbxassetid://72", face_clip("LeftEyeClosed", 0.6, 0.6));
    runtime.add_animation("rbxassetid://73", face_clip("JawDrop", 1.0, 1.0));
    let face = |frames| {
        world.frames(frames);
        world.eval(
            r#"
            local face = game.Players.LocalPlayer.Character.Head.FaceControls
            print(string.format("%.2f %.2f", face.JawDrop or 0, face.LeftEyeClosed or 0))
            "#,
        )[0]
        .clone()
    };
    let dress = |mood: i64, still: bool| {
        world.eval(&format!(
            "local description = Instance.new('HumanoidDescription')
            description.MoodAnimation, description.StaticFacialAnimation = {mood}, {still}
            game.Players.LocalPlayer.Character.Humanoid:ApplyDescription(description)"
        ));
    };
    dress(71, false);
    world.frames(5);
    assert_eq!(world.playing(), ["idle"], "a head with no face has no mood");
    world.eval("Instance.new('FaceControls').Parent = game.Players.LocalPlayer.Character.Head");
    world.frames(5);
    assert_eq!(world.playing(), ["idle", "mood"]);
    let (one, other) = (face(1), face(20));
    assert_ne!(one, other, "it goes on");
    assert!(one.ends_with(" 0.00"));

    let play = |id: u32| {
        world.eval(&format!(
            "local animation = Instance.new('Animation')
            animation.AnimationId = 'rbxassetid://{id}'
            local track = game.Players.LocalPlayer.Character.Humanoid:LoadAnimation(animation)
            track.Priority = Enum.AnimationPriority.Action
            track:Play(0)"
        ));
    };
    play(72);
    assert!(face(5).ends_with(" 0.60"));
    play(73);
    assert_eq!(face(5), "1.00 0.60", "over the mood");

    // A face that stands still wears the mood as it begins, whatever else plays.
    dress(71, true);
    assert_eq!(face(5), "0.20 0.00");
    assert_eq!(face(20), "0.20 0.00");
    dress(0, false);
    assert_eq!(face(5), "1.00 0.60");
    assert!(!world.playing().contains(&"mood".to_owned()));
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
    let all = [
        (12.0, 0.0),
        (2.6, 0.0),
        (2.25, 0.25),
        (2.0, 0.5),
        (1.75, 0.75),
        (1.5, 1.0),
        (0.5, 1.0),
        (6.0, 0.0),
    ];
    // Of the other rigs what matters is that all of them fades.
    let [far, _, _, half, ..] = all;
    let some = [far, half];
    for (world, distances) in [
        (World::new(), &all[..]),
        (own(classic_rig().unwrap(), false), &some),
        (own(default_rig().unwrap(), true), &some),
    ] {
        world.frames(30);
        world.eval(DRESSED);
        for &(distance, wanted) in distances {
            world.eval(&format!(
                "local player = game.Players.LocalPlayer
                player.CameraMinZoomDistance = 0.5
                player.CameraMaxZoomDistance = {distance}
                player.CameraMinZoomDistance = {distance}"
            ));
            world.frames(60);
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
