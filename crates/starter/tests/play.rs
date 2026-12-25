//! The default scripts at work: synthetic keyboard and mouse input goes in the way a
//! window pushes it, and the character, the camera and the animations are watched.

mod support;

use placewright_core::value::vector::{dot, length, sub};
use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_script::{InputEvent, Key, MouseBehavior, MouseButton};
use placewright_starter::defaults::Wanted;
use placewright_testkit::world::anchored;
use support::{add_script, place, starter_container, unit, World};

/// How fast the character moves over the ground, in studs a second, measured over
/// the next `frames` frames, and the way it went.
fn travel(world: &World, frames: usize) -> (f32, [f32; 3]) {
    let from = world.position();
    world.frames(frames);
    let moved = sub(world.position(), from);
    let flat = [moved[0], 0.0, moved[2]];
    let seconds = frames as f32 / 60.0;
    (length(flat) / seconds, unit(flat))
}

/// The way the camera looks, flattened to the ground.
fn camera_heading(world: &World) -> [f32; 3] {
    let look = world.camera().look_vector();
    unit([look[0], 0.0, look[2]])
}

fn local_modifier(world: &World, part: &str) -> Value {
    let part = world.child(world.character(), part).unwrap();
    let model = world.model.borrow();
    model.get(part, "LocalTransparencyModifier").unwrap()
}

#[test]
fn the_keys_walk_the_character_the_way_the_camera_faces() {
    let world = World::new();
    world.frames(30);
    // The camera starts behind the character, which faces -Z.
    let heading = camera_heading(&world);
    assert!(dot(heading, [0.0, 0.0, -1.0]) > 0.999, "{heading:?}");

    world.key(Key::W, true);
    world.frames(30);
    let (speed, way) = travel(&world, 60);
    assert!((speed - 16.0).abs() < 0.2, "{speed}");
    assert!(dot(way, heading) > 0.999, "{way:?}");

    // Releasing the key stops it.
    world.key(Key::W, false);
    world.frames(30);
    let (speed, _) = travel(&world, 30);
    assert!(speed < 0.01, "{speed}");

    // Each key and arrow, alone and together.
    let right = [1.0, 0.0, 0.0];
    let back = [0.0, 0.0, 1.0];
    let diagonal = unit([-1.0, 0.0, -1.0]);
    let cases: [(&[Key], [f32; 3]); 6] = [
        (&[Key::S], back),
        (&[Key::D], right),
        (&[Key::A], [-1.0, 0.0, 0.0]),
        (&[Key::Up], [0.0, 0.0, -1.0]),
        (&[Key::Down], back),
        (&[Key::W, Key::A], diagonal),
    ];
    for (keys, wanted) in cases {
        for key in keys {
            world.key(*key, true);
        }
        world.frames(30);
        let (speed, way) = travel(&world, 30);
        assert!((speed - 16.0).abs() < 0.2, "{keys:?}: {speed}");
        assert!(dot(way, wanted) > 0.999, "{keys:?}: {way:?}");
        for key in keys {
            world.key(*key, false);
        }
        world.frames(30);
    }
    // Opposite keys cancel.
    world.key(Key::W, true);
    world.key(Key::S, true);
    world.frames(30);
    assert!(travel(&world, 30).0 < 0.01);
}

#[test]
fn dragging_with_the_right_button_turns_the_camera_and_the_walk() {
    let world = World::new();
    world.frames(30);
    // Without the button the mouse turns nothing.
    world.mouse([225.0, 0.0]);
    world.frames(2);
    assert!(dot(camera_heading(&world), [0.0, 0.0, -1.0]) > 0.999);

    // 225 pixels to the right is a quarter turn to the right: from -Z to +X.
    world.push(InputEvent::MouseButtonDown(MouseButton::Right));
    world.frames(1);
    assert_eq!(
        world.runtime.mouse_behavior(),
        MouseBehavior::LockCurrentPosition
    );
    world.mouse([125.0, 0.0]);
    world.mouse([100.0, 0.0]);
    world.frames(1);
    world.push(InputEvent::MouseButtonUp(MouseButton::Right));
    world.frames(2);
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::Default);
    let heading = camera_heading(&world);
    assert!(dot(heading, [1.0, 0.0, 0.0]) > 0.999, "{heading:?}");

    world.key(Key::W, true);
    world.frames(30);
    let (speed, way) = travel(&world, 60);
    assert!((speed - 16.0).abs() < 0.2, "{speed}");
    assert!(dot(way, [1.0, 0.0, 0.0]) > 0.999, "{way:?}");
    world.key(Key::W, false);

    // The mouse moved down looks down, and stops short of straight down.
    let before = world.camera().look_vector()[1];
    world.push(InputEvent::MouseButtonDown(MouseButton::Right));
    world.mouse([0.0, 50.0]);
    world.frames(1);
    let after = world.camera().look_vector()[1];
    assert!(after < before - 0.2, "{before} to {after}");
    world.mouse([0.0, 5000.0]);
    world.frames(1);
    let steepest = world.camera().look_vector()[1];
    assert!(
        (steepest + 80f32.to_radians().sin()).abs() < 0.001,
        "{steepest}"
    );
    world.push(InputEvent::MouseButtonUp(MouseButton::Right));

    // The arrows turn it too: half a second is 60 degrees to the left.
    let from = camera_heading(&world);
    world.key(Key::Left, true);
    world.frames(30);
    world.key(Key::Left, false);
    world.frames(1);
    let turned = dot(camera_heading(&world), from);
    assert!((turned - 0.5).abs() < 0.01, "{turned}");
}

#[test]
fn space_jumps_and_keeps_jumping_while_it_is_held() {
    let world = World::new();
    world.frames(60);
    let standing = world.position()[1];
    world.eval(
        r#"
        _G.jumps = 0
        local humanoid = game:GetService("Players").LocalPlayer.Character.Humanoid
        humanoid.StateChanged:Connect(function(_, new)
            if new == Enum.HumanoidStateType.Jumping then
                _G.jumps += 1
            end
        end)
        "#,
    );
    world.key(Key::Space, true);
    let mut highest = standing;
    for frame in 0..180 {
        world.frames(1);
        highest = highest.max(world.position()[1]);
        if frame == 30 {
            // The Baseplate's jump is 7.2 studs high.
            assert!(
                (highest - standing - 7.2).abs() < 0.1,
                "{}",
                highest - standing
            );
        }
    }
    let held = world.eval("print(_G.jumps)")[0].parse::<u32>().unwrap();
    assert!(held >= 3, "{held} jumps in three seconds");
    // Every jump of a held key starts from the floor, so none goes higher than the first.
    assert!(
        (highest - standing - 7.2).abs() < 0.1,
        "{}",
        highest - standing
    );

    // Once it is released the character lands and stays down.
    world.key(Key::Space, false);
    world.frames(90);
    let after = world.eval("print(_G.jumps)")[0].parse::<u32>().unwrap();
    assert!(after <= held + 1);
    world.frames(60);
    assert!((world.position()[1] - standing).abs() < 0.01);
    assert_eq!(world.eval("print(_G.jumps)")[0], after.to_string());
}

#[test]
fn the_camera_follows_at_its_distance_and_looks_at_the_character() {
    let world = World::new();
    world.frames(60);
    // About 12.5 studs behind and above, looking 15 degrees down.
    assert!((world.camera_distance() - 12.5).abs() < 0.01);
    let camera = world.camera();
    let head = world.head();
    assert!((camera.position[1] - head[1] - 12.5 * 15f32.to_radians().sin()).abs() < 0.01);
    assert!(camera.position[2] > head[2] + 12.0);

    world.key(Key::W, true);
    world.key(Key::D, true);
    for frame in 0..240 {
        world.frames(1);
        if frame == 100 {
            world.key(Key::Space, true);
        }
        if frame == 110 {
            world.key(Key::Space, false);
        }
        // It trails a moving character by a little, and no more. Level ground is
        // followed closely; a jump is quick and is trailed further.
        let (slack, aim_wanted) = if (100..140).contains(&frame) {
            (1.5, 0.99)
        } else {
            (0.5, 0.9995)
        };
        let distance = world.camera_distance();
        assert!((distance - 12.5).abs() < slack, "frame {frame}: {distance}");
        let camera = world.camera();
        let to_head = unit(sub(world.head(), camera.position));
        let aim = dot(to_head, camera.look_vector());
        assert!(aim > aim_wanted, "frame {frame}: {aim}");
    }
    assert!(length(sub(world.position(), [0.0, 3.191, 0.0])) > 40.0);

    // Standing again, it closes on its distance exactly.
    world.key(Key::W, false);
    world.key(Key::D, false);
    world.frames(60);
    assert!((world.camera_distance() - 12.5).abs() < 0.01);
    let focus = world.eval("print(workspace.CurrentCamera.Focus.Position)");
    let [x, y, z] = world.head();
    let wanted = world.eval(&format!("print(Vector3.new({x}, {y}, {z}))"));
    assert_eq!(focus, wanted);
}

#[test]
fn the_wheel_zooms_between_the_limits_and_all_the_way_in_is_first_person() {
    let world = World::new();
    world.frames(60);
    assert_eq!(local_modifier(&world, "Head"), Value::Number(0.0));

    // One notch towards the character is a fifth nearer; it closes smoothly.
    world.push(InputEvent::MouseWheel(1.0));
    world.frames(1);
    let started = world.camera_distance();
    assert!(started < 12.5 && started > 10.5, "{started}");
    world.frames(60);
    assert!((world.camera_distance() - 9.375).abs() < 0.01);
    // And back out, with the key.
    world.key(Key::O, true);
    world.key(Key::O, false);
    world.frames(60);
    let out = world.camera_distance();
    assert!((out - 9.375 * 1.25).abs() < 0.01, "{out}");

    // Far more notches than there is room for stop at the place's nearest distance.
    world.push(InputEvent::MouseWheel(40.0));
    world.frames(60);
    assert!((world.camera_distance() - 0.5).abs() < 0.01);
    // First person: the mouse is held and the character is not drawn.
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::LockCenter);
    // The arrow does not show while the mouse is held so, and what the game set of the
    // pointer stays as it was.
    assert_eq!(world.runtime.mouse_icon(), "");
    assert!(world.runtime.mouse_icon_enabled());
    for part in ["Head", "UpperTorso", "LeftFoot", "HumanoidRootPart"] {
        assert_eq!(local_modifier(&world, part), Value::Number(1.0), "{part}");
    }
    // The held mouse turns the view with no button, and the character with it.
    world.mouse([225.0, 0.0]);
    world.frames(10);
    assert!(dot(camera_heading(&world), [1.0, 0.0, 0.0]) > 0.999);
    let facing = world.cframe(world.root()).look_vector();
    assert!(dot(facing, [1.0, 0.0, 0.0]) > 0.999, "{facing:?}");

    // One notch out leaves first person.
    world.push(InputEvent::MouseWheel(-1.0));
    world.frames(60);
    assert!((world.camera_distance() - 1.5).abs() < 0.01);
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::Default);
    world.push(InputEvent::MouseWheel(-2.0));
    world.frames(60);
    assert_eq!(local_modifier(&world, "Head"), Value::Number(0.0));

    // And far more out stop at the place's farthest.
    world.push(InputEvent::MouseWheel(-400.0));
    world.frames(120);
    let farthest = world.camera_distance();
    assert!((farthest - 128.0).abs() < 0.01, "{farthest}");
}

#[test]
fn the_animation_follows_what_the_character_does() {
    let world = World::new();
    world.frames(60);
    assert_eq!(world.playing(), ["idle"]);

    world.key(Key::W, true);
    world.frames(30);
    assert_eq!(world.playing(), ["idle", "walk"]);
    // The walk is authored for the Baseplate's walk speed.
    let speed = world.eval(
        r#"
        local animator = game:GetService("Players").LocalPlayer.Character.Humanoid.Animator
        for _, track in animator:GetPlayingAnimationTracks() do
            if track.Animation.Name == "walk" then
                print(math.round(track.Speed * 100))
            end
        end
        "#,
    );
    assert_eq!(speed, ["100"]);

    // A jump while walking: the jump, then the fall under it, then the walk again.
    world.key(Key::Space, true);
    world.frames(3);
    world.key(Key::Space, false);
    assert_eq!(world.playing(), ["fall", "idle", "jump"]);
    world.frames(24);
    assert_eq!(world.playing(), ["fall", "idle"]);
    world.frames(30);
    assert_eq!(world.playing(), ["idle", "walk"]);

    world.key(Key::W, false);
    world.frames(30);
    assert_eq!(world.playing(), ["idle"]);

    // A slower walk plays the clip slower.
    world.eval(r#"game:GetService("Players").LocalPlayer.Character.Humanoid.WalkSpeed = 8"#);
    world.key(Key::W, true);
    world.frames(30);
    let weights = world.eval(
        r#"
        local animator = game:GetService("Players").LocalPlayer.Character.Humanoid.Animator
        for _, track in animator:GetPlayingAnimationTracks() do
            if track.Animation.Name == "walk" then
                print(math.round(track.Speed * 100), track.WeightCurrent)
            end
        end
        "#,
    );
    assert_eq!(weights, ["50 1"]);
}

#[test]
fn a_swimmer_strokes_as_fast_as_it_swims_and_treads_water_when_still() {
    let mut model = place();
    let workspace = model.service("Workspace").unwrap();
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    let world = World::over(model, Wanted::ALL);
    world.frames(30);
    // Water 24 studs deep over the floor: it floats up, stroking slowly.
    world.eval(
        "workspace.Terrain:FillBlock(CFrame.new(0, 12, 0), Vector3.new(400, 24, 400), Enum.Material.Water)",
    );
    world.frames(60);
    assert_eq!(world.playing(), ["idle", "swim"]);
    let rate = || {
        world.eval(
            r#"
            local animator = game:GetService("Players").LocalPlayer.Character.Humanoid.Animator
            for _, track in animator:GetPlayingAnimationTracks() do
                if track.Animation.Name == "swim" then
                    print(math.round(track.Speed * 10))
                end
            end
            "#,
        )
    };
    assert_eq!(rate(), ["4"]);
    world.frames(360);
    assert_eq!(world.playing(), ["idle", "swimidle"]);

    world.key(Key::W, true);
    world.frames(60);
    assert_eq!(world.playing(), ["idle", "swim"]);
    assert_eq!(rate(), ["10"]);
    // The camera looks down a little, and the swim is level all the same; looking
    // further down, it dives.
    let height = || world.position()[1];
    let level = height();
    assert!((level - 24.0).abs() < 0.3, "{level}");
    world.push(InputEvent::MouseButtonDown(MouseButton::Right));
    world.mouse([0.0, 200.0]);
    world.frames(2);
    world.push(InputEvent::MouseButtonUp(MouseButton::Right));
    world.frames(60);
    let dived = height();
    assert!(dived < level - 3.0, "{dived} from {level}");

    // A jump near the surface leaves the water for the jump and the fall.
    world.key(Key::W, false);
    world.frames(300);
    world.key(Key::Space, true);
    world.frames(2);
    world.key(Key::Space, false);
    world.frames(12);
    assert_eq!(world.playing(), ["fall", "idle", "jump"]);
    world.frames(180);
    assert_eq!(world.playing(), ["idle", "swimidle"]);
}

#[test]
fn the_defaults_work_the_same_when_signals_are_immediate() {
    let mut model = place();
    let workspace = model.service("Workspace").unwrap();
    let immediate = Value::enum_item("SignalBehavior", 1);
    model.set(workspace, "SignalBehavior", immediate).unwrap();
    let world = World::over(model, placewright_starter::defaults::Wanted::ALL);
    world.frames(60);
    assert_eq!(world.playing(), ["idle"]);
    assert!((world.camera_distance() - 12.5).abs() < 0.01);

    world.key(Key::W, true);
    world.frames(30);
    let (speed, way) = travel(&world, 30);
    assert!((speed - 16.0).abs() < 0.2, "{speed}");
    assert!(dot(way, [0.0, 0.0, -1.0]) > 0.999, "{way:?}");
    assert_eq!(world.playing(), ["idle", "walk"]);

    world.key(Key::Space, true);
    world.frames(3);
    world.key(Key::Space, false);
    assert_eq!(world.playing(), ["fall", "idle", "jump"]);
    world.frames(60);
    assert_eq!(world.playing(), ["idle", "walk"]);

    world.eval(r#"game:GetService("Players").LocalPlayer:LoadCharacter()"#);
    world.frames(60);
    assert!(world.child(world.character(), "DefaultAnimate").is_some());
    let (speed, _) = travel(&world, 30);
    assert!((speed - 16.0).abs() < 0.2, "{speed}");
    assert_eq!(world.playing(), ["idle", "walk"]);
}

#[test]
fn a_wall_or_the_ground_behind_the_camera_pulls_it_in() {
    let mut model = place();
    // A wall 6 studs behind where the character spawns.
    anchored(
        &mut model,
        "Part",
        "Wall",
        CFrame::from_position([0.0, 10.0, 6.5]),
        [40.0, 20.0, 1.0],
    );
    let world = World::over(model, placewright_starter::defaults::Wanted::ALL);
    world.frames(60);
    let camera = world.camera();
    // In front of the wall's near face at Z = 6, and clear of it.
    assert!(camera.position[2] < 6.0 - 0.5, "{:?}", camera.position);
    assert!(camera.position[2] > 4.0, "{:?}", camera.position);

    // Walking away from the wall lets it out again, smoothly.
    world.key(Key::W, true);
    world.frames(120);
    world.key(Key::W, false);
    world.frames(60);
    assert!((world.camera_distance() - 12.5).abs() < 0.01);

    // Looking up from below would put the camera under the floor: it stays above.
    world.push(InputEvent::MouseButtonDown(MouseButton::Right));
    world.mouse([0.0, -5000.0]);
    world.frames(60);
    let camera = world.camera();
    assert!(camera.look_vector()[1] > 0.9);
    assert!(camera.position[1] > 0.5, "{:?}", camera.position);
    assert!(world.camera_distance() < 6.0);
}

#[test]
fn shift_holds_the_mouse_and_turns_the_character_with_the_camera() {
    let world = World::new();
    world.frames(60);
    world.key(Key::LeftShift, true);
    world.key(Key::LeftShift, false);
    world.frames(2);
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::LockCenter);
    // The pointer becomes the mouse lock one, which the scene crate draws.
    assert_eq!(
        world.runtime.mouse_icon(),
        "placewright://cursors/mouse-lock"
    );
    // The camera sits over the right shoulder.
    let camera = world.camera();
    assert!(
        (camera.position[0] - 1.75).abs() < 0.01,
        "{:?}",
        camera.position
    );

    world.mouse([-225.0, 0.0]);
    world.frames(10);
    assert!(dot(camera_heading(&world), [-1.0, 0.0, 0.0]) > 0.999);
    let facing = world.cframe(world.root()).look_vector();
    assert!(dot(facing, [-1.0, 0.0, 0.0]) > 0.999, "{facing:?}");

    // Walking backwards keeps the character facing the way the camera does.
    world.key(Key::S, true);
    world.frames(30);
    let (speed, way) = travel(&world, 60);
    assert!((speed - 16.0).abs() < 0.2, "{speed}");
    assert!(dot(way, [1.0, 0.0, 0.0]) > 0.999, "{way:?}");
    let facing = world.cframe(world.root()).look_vector();
    assert!(dot(facing, [-1.0, 0.0, 0.0]) > 0.999, "{facing:?}");
    world.key(Key::S, false);

    // Shift again gives the mouse back, and the character turns as it walks.
    world.key(Key::RightShift, true);
    world.key(Key::RightShift, false);
    world.frames(2);
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::Default);
    assert_eq!(world.runtime.mouse_icon(), "");
    world.key(Key::S, true);
    world.frames(60);
    let facing = world.cframe(world.root()).look_vector();
    assert!(dot(facing, [1.0, 0.0, 0.0]) > 0.999, "{facing:?}");
}

#[test]
fn a_place_can_take_the_controls_and_the_camera_away() {
    let world = World::new();
    world.frames(60);
    world.eval(
        r#"
        local player = game:GetService("Players").LocalPlayer
        player.DevComputerMovementMode = Enum.DevComputerMovementMode.Scriptable
        local camera = workspace.CurrentCamera
        camera.CameraType = Enum.CameraType.Scriptable
        camera.CFrame = CFrame.new(0, 50, 0)
        "#,
    );
    world.key(Key::W, true);
    world.key(Key::Space, true);
    world.push(InputEvent::MouseButtonDown(MouseButton::Right));
    world.mouse([100.0, 100.0]);
    world.push(InputEvent::MouseWheel(3.0));
    let (speed, _) = travel(&world, 60);
    assert!(speed < 0.01, "{speed}");
    assert!((world.position()[1] - 4.191).abs() < 0.01);
    assert_eq!(world.camera().position, [0.0, 50.0, 0.0]);
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::Default);

    // Handing both back resumes them.
    world.eval(
        r#"
        local player = game:GetService("Players").LocalPlayer
        player.DevComputerMovementMode = Enum.DevComputerMovementMode.UserChoice
        workspace.CurrentCamera.CameraType = Enum.CameraType.Custom
        "#,
    );
    world.frames(30);
    let (speed, _) = travel(&world, 30);
    assert!((speed - 16.0).abs() < 0.2, "{speed}");
    assert!(world.camera_distance() < 13.5);
}

#[test]
fn a_places_own_player_module_runs_in_place_of_the_defaults() {
    let mut model = place();
    let player_scripts = starter_container(&model, "StarterPlayerScripts");
    add_script(
        &mut model,
        "LocalScript",
        "PlayerModule",
        "print('the place drives', script.Parent.ClassName)",
        player_scripts,
    );
    let world = World::over(model, placewright_starter::defaults::Wanted::ALL);
    let printed: Vec<String> = world.output.borrow().iter().map(|o| o.1.clone()).collect();
    assert_eq!(printed, ["the place drives PlayerScripts"]);
    let before = world.camera();
    world.key(Key::W, true);
    world.frames(60);
    assert!(travel(&world, 30).0 < 0.01);
    assert_eq!(world.camera(), before);
    // The animation script is still ours.
    assert_eq!(world.playing(), ["idle"]);
}
