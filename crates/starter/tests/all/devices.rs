//! The default controls and camera with a gamepad, with fingers and with clicks, and what
//! the camera does for each `CameraType` and mode.

use crate::support::{place, unit, World};
use placewright_core::input::{Devices, PadButton, PadKind, Stick, TouchPhase};
use placewright_core::value::vector::{dot, length, sub};
use placewright_core::value::CFrame;
use placewright_script::{InputEvent, Key, MouseButton};
use placewright_testworld::anchored;

fn stick(stick: Stick, x: f32, y: f32) -> InputEvent {
    InputEvent::PadStick {
        pad: 0,
        stick,
        position: [x, y],
    }
}

fn button(button: PadButton, value: f32) -> InputEvent {
    InputEvent::PadButton {
        pad: 0,
        button,
        value,
    }
}

fn touch(id: u64, phase: TouchPhase, x: f32, y: f32) -> InputEvent {
    InputEvent::Touch {
        id,
        phase,
        position: [x, y],
    }
}

fn with_pad() -> World {
    let world = World::new();
    world.frames(30);
    world.push(InputEvent::PadConnected {
        pad: 0,
        kind: PadKind::Plain,
        rumble: false,
    });
    world.frames(1);
    world
}

/// A world on a phone: fingers, and no keyboard or mouse.
fn on_a_phone() -> World {
    let world = World::new();
    world.push(InputEvent::Devices(Devices {
        keyboard: false,
        mouse: false,
        touch: true,
        touch_screen: true,
        accelerometer: false,
        gyroscope: false,
    }));
    world.frames(30);
    world
}

/// How far the character goes in so many frames, over the ground.
fn moved(world: &World, frames: usize) -> [f32; 3] {
    let from = world.position();
    world.frames(frames);
    let by = sub(world.position(), from);
    [by[0], 0.0, by[2]]
}

fn number(world: &World, source: &str) -> f32 {
    world.eval(source)[0].parse().unwrap()
}

/// How far the camera is from what it looks at.
fn distance(world: &World) -> f32 {
    number(
        world,
        "local c = workspace.CurrentCamera print((c.CFrame.Position - c.Focus.Position).Magnitude)",
    )
}

#[test]
fn a_gamepad_walks_jumps_turns_and_zooms() {
    let world = with_pad();
    world.push(stick(Stick::Left, 0.0, 1.0));
    world.frames(30);
    let went = moved(&world, 60);
    assert!((length(went) - 16.0).abs() < 0.3, "{went:?}");
    assert!(dot(unit(went), [0.0, 0.0, -1.0]) > 0.99);
    // Halfway from the dead zone to the rim is half as fast.
    world.push(stick(Stick::Left, 0.6, 0.0));
    world.frames(30);
    let slow = length(moved(&world, 60));
    assert!((slow - 8.0).abs() < 0.5, "{slow}");
    world.push(stick(Stick::Left, 0.0, 0.0));
    world.frames(30);
    assert!(length(moved(&world, 10)) < 0.01);

    let height = world.position()[1];
    world.push(button(PadButton::A, 1.0));
    world.frames(12);
    assert!(world.position()[1] > height + 2.0);
    world.push(button(PadButton::A, 0.0));
    world.frames(60);

    let before = world.camera().look_vector();
    world.push(stick(Stick::Right, 1.0, 0.0));
    world.frames(27);
    world.push(stick(Stick::Right, 0.0, 0.0));
    world.frames(2);
    // 200 degrees a second for 0.45 seconds: a quarter turn to the right.
    let after = world.camera().look_vector();
    assert!(
        dot(unit([after[0], 0.0, after[2]]), [1.0, 0.0, 0.0]) > 0.99,
        "{before:?} {after:?}"
    );

    let far = distance(&world);
    world.push(button(PadButton::R3, 1.0));
    world.push(button(PadButton::R3, 0.0));
    world.frames(60);
    assert!(far < 13.0 && (distance(&world) - 20.0).abs() < 0.1);
    world.push(button(PadButton::R3, 1.0));
    world.frames(60);
    assert!(distance(&world) < 1.0);
}

#[test]
fn a_place_takes_the_controls_by_sinking_the_player_actions() {
    let world = with_pad();
    world.eval(
        r#"
        game:GetService("ContextActionService"):BindAction("freeze", function()
            return Enum.ContextActionResult.Sink
        end, false, unpack(Enum.PlayerActions:GetEnumItems()))
        "#,
    );
    world.key(Key::W, true);
    world.frames(10);
    assert!(length(moved(&world, 30)) < 0.01);
    world.key(Key::W, false);
    world.eval(r#"game:GetService("ContextActionService"):UnbindAction("freeze")"#);
    world.key(Key::W, true);
    world.frames(10);
    assert!(length(moved(&world, 30)) > 5.0);
}

#[test]
fn a_thumb_walks_and_another_finger_turns_the_camera_meanwhile() {
    let world = on_a_phone();
    let gui = "game.Players.LocalPlayer.PlayerGui.TouchGui.TouchControlFrame";
    assert_eq!(
        world.eval(&format!(
            "print({gui}.Thumbstick.Visible, {gui}.Trail.Visible, {gui}.JumpButton.Visible)"
        )),
        ["true false true"]
    );
    world.push(touch(1, TouchPhase::Began, 200.0, 550.0));
    world.push(touch(1, TouchPhase::Moved, 200.0, 420.0));
    world.frames(30);
    assert_eq!(
        world.eval(&format!(
            "print({gui}.Thumbstick.Visible, {gui}.Trail.Visible)"
        )),
        ["false true"]
    );
    let went = moved(&world, 60);
    assert!((length(went) - 16.0).abs() < 0.3, "{went:?}");
    assert!(dot(unit(went), [0.0, 0.0, -1.0]) > 0.99, "{went:?}");

    let before = world.camera().look_vector();
    world.push(touch(2, TouchPhase::Began, 800.0, 200.0));
    world.push(touch(2, TouchPhase::Moved, 900.0, 200.0));
    world.push(touch(2, TouchPhase::Ended, 900.0, 200.0));
    world.frames(1);
    let after = world.camera().look_vector();
    assert!(after[0] > before[0] + 0.3, "{before:?} {after:?}");
    world.push(touch(1, TouchPhase::Ended, 200.0, 420.0));
    world.frames(30);
    assert!(length(moved(&world, 10)) < 0.01);

    // Two fingers apart bring the camera nearer.
    let far = distance(&world);
    world.push(touch(3, TouchPhase::Began, 700.0, 200.0));
    world.push(touch(4, TouchPhase::Began, 800.0, 200.0));
    world.push(touch(4, TouchPhase::Moved, 900.0, 200.0));
    world.push(touch(3, TouchPhase::Ended, 700.0, 200.0));
    world.push(touch(4, TouchPhase::Ended, 900.0, 200.0));
    world.frames(60);
    assert!((distance(&world) - far / 2.0).abs() < 0.3);

    // The button jumps, and the place can take the controls away.
    let at = world.eval(&format!(
        "local b = {gui}.JumpButton local m = b.AbsolutePosition + b.AbsoluteSize / 2 print(m.X) print(m.Y)"
    ));
    let [x, y] = [
        at[0].parse::<f32>().unwrap(),
        at[1].parse::<f32>().unwrap() + 58.0,
    ];
    let height = world.position()[1];
    world.push(touch(5, TouchPhase::Began, x, y));
    world.frames(12);
    assert!(world.position()[1] > height + 2.0);
    world.push(touch(5, TouchPhase::Ended, x, y));
    world.eval("game.UserInputService.ModalEnabled = true");
    world.frames(2);
    assert_eq!(
        world.eval("print(game.Players.LocalPlayer.PlayerGui.TouchGui.Enabled)"),
        ["false"]
    );
}

#[test]
fn every_touch_mode_walks_or_leaves_it_to_the_place() {
    for (mode, walks) in [
        ("Thumbstick", true),
        ("DPad", true),
        ("Thumbpad", true),
        ("Scriptable", false),
    ] {
        let world = on_a_phone();
        world.eval(&format!(
            "game.Players.LocalPlayer.DevTouchMovementMode = Enum.DevTouchMovementMode.{mode}"
        ));
        world.frames(2);
        let middle = world.eval(
            "local b = game.Players.LocalPlayer.PlayerGui.TouchGui.TouchControlFrame.Thumbstick
            local m = b.AbsolutePosition + b.AbsoluteSize / 2 print(m.X) print(m.Y - b.AbsoluteSize.Y / 2)",
        );
        let at: Vec<f32> = middle.iter().map(|n| n.parse().unwrap()).collect();
        world.push(touch(1, TouchPhase::Began, at[0], at[1] + 60.0));
        world.frames(30);
        let went = moved(&world, 30);
        assert_eq!(length(went) > 5.0, walks, "{mode}: {went:?}");
    }
}

#[test]
fn a_click_is_walked_to() {
    let world = World::new();
    world.eval(
        "game.Players.LocalPlayer.DevComputerMovementMode = Enum.DevComputerMovementMode.ClickToMove",
    );
    world.frames(30);
    let at = world.eval(
        "local p = workspace.CurrentCamera:WorldToViewportPoint(Vector3.new(6, 0, -10)) print(p.X) print(p.Y)",
    );
    let position = [at[0].parse().unwrap(), at[1].parse().unwrap()];
    world.push(InputEvent::MouseMove {
        position,
        delta: [0.0; 2],
    });
    world.push(InputEvent::MouseButtonDown(MouseButton::Left));
    world.push(InputEvent::MouseButtonUp(MouseButton::Left));
    world.frames(120);
    let there = world.position();
    let off = length([there[0] - 6.0, 0.0, there[2] + 10.0]);
    assert!(off < 2.5, "{there:?}");
    world.key(Key::W, true);
    assert!(length(moved(&world, 30)) < 0.1);
}

#[test]
fn a_click_behind_a_wall_is_walked_to_and_one_out_of_reach_is_not() {
    let world = World::new();
    world.eval(
        r#"
        game.Players.LocalPlayer.DevComputerMovementMode = Enum.DevComputerMovementMode.ClickToMove
        -- A wall seen over by the camera, a block on the way round it and a tower.
        function _G.block(name, size, at)
            local part = Instance.new("Part")
            part.Name, part.Anchored, part.Size, part.Position = name, true, size, at
            part.Parent = workspace
        end
        _G.block("Wall", Vector3.new(24, 8, 1), Vector3.new(0, 4, -12))
        _G.block("Tower", Vector3.new(8, 30, 8), Vector3.new(30, 15, -30))
        "#,
    );
    world.frames(30);
    let click = |at: &str| {
        // From above, so that nothing hides the place.
        let seen = world.eval(&format!(
            "local camera, at = workspace.CurrentCamera, Vector3.new({at})
            camera.CameraType = Enum.CameraType.Scriptable
            camera.CFrame = CFrame.lookAt(at + Vector3.new(0, 60, 1), at)
            local p = camera:WorldToViewportPoint(at) print(p.X) print(p.Y)"
        ));
        let position = [seen[0].parse().unwrap(), seen[1].parse().unwrap()];
        world.push(InputEvent::MouseMove {
            position,
            delta: [0.0; 2],
        });
        world.push(InputEvent::MouseButtonDown(MouseButton::Left));
        world.push(InputEvent::MouseButtonUp(MouseButton::Left));
    };
    let off = |to: [f32; 2]| {
        let there = world.position();
        length([there[0] - to[0], 0.0, there[2] - to[1]])
    };
    click("0, 0, -20");
    world.frames(300);
    assert!(off([0.0, -20.0]) < 1.5, "{:?}", world.position());
    // The way back is closed on one side while it is walked.
    click("0, 0, 0");
    world.frames(20);
    let side = if world.position()[0] > 0.0 { 1 } else { -1 };
    world.eval(&format!(
        r#"_G.block("Gate", Vector3.new(30, 20, 1), Vector3.new({side} * 27, 10, -12))"#
    ));
    world.frames(400);
    assert!(off([0.0, 0.0]) < 1.5, "{:?}", world.position());
    let before = world.position();
    click("30, 30, -30");
    world.frames(120);
    assert!(length(sub(world.position(), before)) < 0.1);
}

#[test]
fn each_camera_type_does_what_it_is_documented_to() {
    let world = World::new();
    world.frames(30);
    world.eval(
        r#"
        _G.camera = workspace.CurrentCamera
        _G.box = Instance.new("Part")
        _G.box.Anchored, _G.box.Position = true, Vector3.new(0, 5, 0)
        _G.box.Parent = workspace
        function _G.try(kind)
            _G.box.CFrame = CFrame.new(0, 5, 0)
            _G.camera.CFrame = CFrame.lookAt(Vector3.new(0, 5, 20), Vector3.new(0, 5, 0))
            _G.camera.CameraSubject = _G.box
            _G.camera.CameraType = kind
        end
        "#,
    );
    let after = |kind: &str| -> Vec<String> {
        world.eval(&format!("_G.try(Enum.CameraType.{kind})"));
        world.frames(3);
        world.eval("_G.box.CFrame = CFrame.new(20, 5, 0) * CFrame.Angles(0, math.rad(90), 0)");
        world.frames(3);
        world.eval(
            "local c = _G.camera.CFrame
            local p, l = c.Position, c.LookVector
            print(math.round(p.X), math.round(p.Y), math.round(p.Z))
            print(math.round(l.X * 10), math.round(l.Z * 10))",
        )
    };
    let clean = |lines: Vec<String>| lines.join(" / ").replace("-0", "0");
    assert_eq!(clean(after("Fixed")), "0 5 20 / 0 -10");
    assert_eq!(clean(after("Watch")), "0 5 20 / 7 -7");
    assert_eq!(clean(after("Track")), "20 5 20 / 0 -10");
    assert_eq!(clean(after("Attach")), "40 5 0 / -10 0");
}

/// What keeps its speed stays where it is in the picture though frames last unevenly long.
#[test]
fn the_camera_is_as_far_behind_whatever_each_frame_lasts() {
    let world = World::new();
    world.frames(30);
    world.eval(
        r#"
        _G.box = Instance.new("Part")
        _G.box.Anchored, _G.box.CanCollide = true, false
        _G.box.Position = Vector3.new(0, 50, 0)
        _G.box.Parent = workspace
        workspace.CurrentCamera.CameraSubject = _G.box
        "#,
    );
    world.frames(60);
    let mut apart: Vec<f32> = Vec::new();
    for frame in 0..60 {
        let lasts = [1.0 / 30.0, 1.0 / 20.0, 1.0 / 60.0][frame % 3];
        world.eval(&format!(
            "_G.box.Position += Vector3.new(80 * {lasts}, 0, 0)"
        ));
        world.runtime.render_step(lasts);
        let behind = world.eval("print(_G.box.Position.X - workspace.CurrentCamera.Focus.X)");
        apart.push(behind[0].parse().unwrap());
    }
    let settled = &apart[20..];
    let most = settled.iter().copied().fold(f32::MIN, f32::max);
    let least = settled.iter().copied().fold(f32::MAX, f32::min);
    assert!(least > 0.5 && most < 1.0, "{settled:?}");
    assert!(most - least < 0.01, "{settled:?}");
}

#[test]
fn a_camera_that_follows_comes_round_and_an_orbital_one_keeps_its_height() {
    for (mode, turns) in [("Classic", false), ("Follow", true)] {
        let world = World::new();
        world.eval(&format!(
            "game.Players.LocalPlayer.DevComputerCameraMode = Enum.DevComputerCameraMovementMode.{mode}"
        ));
        world.frames(70);
        world.key(Key::D, true);
        world.frames(60);
        let turned = world.camera().look_vector()[0].abs() > 0.3;
        assert_eq!(turned, turns, "{mode}");
    }
    let world = World::new();
    world.eval(
        "game.Players.LocalPlayer.DevComputerCameraMode = Enum.DevComputerCameraMovementMode.Orbital",
    );
    world.frames(30);
    let before = world.camera();
    world.push(InputEvent::MouseButtonDown(MouseButton::Right));
    world.mouse([200.0, 200.0]);
    world.frames(2);
    let after = world.camera();
    assert!((before.position[1] - after.position[1]).abs() < 0.05);
    assert!((before.position[0] - after.position[0]).abs() > 5.0);
}

#[test]
fn invisicam_makes_what_is_in_the_way_see_through_and_solid_again() {
    let mut model = place();
    let wall = anchored(
        &mut model,
        "Part",
        "Wall",
        CFrame::from_position([0.0, 10.0, 6.0]),
        [20.0, 20.0, 1.0],
    );
    let world = World::over(model, placewright_starter::defaults::Wanted::ALL);
    let modifier = || {
        let model = world.model.borrow();
        model.read(wall).number("LocalTransparencyModifier", 0.0)
    };
    world.frames(60);
    assert!(distance(&world) < 7.0);
    assert_eq!(modifier(), 0.0);
    world.eval(
        "game.Players.LocalPlayer.DevCameraOcclusionMode = Enum.DevCameraOcclusionMode.Invisicam",
    );
    world.frames(60);
    assert!(distance(&world) > 12.0);
    assert_eq!(modifier(), 0.75);
    world.eval("workspace.Wall.Position = Vector3.new(100, 10, 6)");
    world.frames(2);
    assert_eq!(modifier(), 0.0);
}

#[test]
fn a_gamepad_goes_through_the_tools_and_uses_one() {
    let world = with_pad();
    world.eval(
        r#"
        for _, name in { "Sword", "Torch" } do
            local tool = Instance.new("Tool")
            tool.Name, tool.RequiresHandle = name, false
            tool.Equipped:Connect(function(mouse) print(name, "equipped", mouse) end)
            tool.Activated:Connect(function() print(name, "used") end)
            tool.Deactivated:Connect(function() print(name, "rests") end)
            tool.Parent = game.Players.LocalPlayer.Backpack
        end
        "#,
    );
    world.frames(2);
    let before = world.output.borrow().len();
    for pressed in [PadButton::R1, PadButton::R1, PadButton::R2] {
        for value in [1.0, 0.0] {
            world.push(button(pressed, value));
            world.frames(2);
        }
    }
    let told: Vec<String> = world.output.borrow()[before..]
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert_eq!(
        told,
        [
            "Sword equipped PlayerMouse",
            "Torch equipped PlayerMouse",
            "Torch used",
            "Torch rests",
        ]
    );
}

#[test]
fn a_vehicle_is_driven_its_own_way_wherever_the_camera_looks() {
    let world = with_pad();
    world.eval(
        r#"
        local seat = Instance.new("VehicleSeat")
        seat.Anchored, seat.CFrame = true, CFrame.new(20, 2, 0) * CFrame.Angles(0, math.rad(90), 0)
        seat.Parent = workspace
        _G.seat = seat
        seat:Sit(game.Players.LocalPlayer.Character.Humanoid)
        "#,
    );
    world.frames(10);
    world.push(button(PadButton::R2, 1.0));
    world.push(stick(Stick::Left, 1.0, 0.0));
    world.frames(5);
    assert_eq!(
        world.eval("print(_G.seat.Throttle, _G.seat.Steer)"),
        ["1 1"]
    );
    world.push(button(PadButton::R2, 0.0));
    world.push(button(PadButton::L2, 1.0));
    world.push(stick(Stick::Left, 0.0, 0.0));
    world.key(Key::A, true);
    world.frames(5);
    assert_eq!(
        world.eval("print(_G.seat.Throttle, _G.seat.Steer)"),
        ["-1 -1"]
    );
}

#[test]
fn what_is_selected_has_an_outline() {
    let world = with_pad();
    world.eval(
        r#"
        local screen = Instance.new("ScreenGui")
        local b = Instance.new("TextButton")
        b.Position, b.Size = UDim2.fromOffset(50, 60), UDim2.fromOffset(200, 40)
        b.Parent = screen
        screen.Parent = game.Players.LocalPlayer.PlayerGui
        _G.button = b
        "#,
    );
    world.push(button(PadButton::Select, 1.0));
    world.push(button(PadButton::Select, 0.0));
    world.frames(2);
    let outline = "local s = game.CoreGui.DefaultSelection
        print(s.Enabled, s.Selection.AbsolutePosition, s.Selection.AbsoluteSize)";
    assert_eq!(world.eval(outline), ["true 50, 60 200, 40"]);
    world.eval("_G.button:Destroy()");
    world.frames(2);
    assert_eq!(world.eval("print(game.GuiService.SelectedObject)"), ["nil"]);
    assert!(world.eval(outline)[0].starts_with("false"));
}

#[test]
fn a_place_turns_the_controls_off_and_on_through_the_player_module() {
    let world = with_pad();
    let ask = |what: &str| {
        let get = "local controls = require(game.Players.LocalPlayer.PlayerScripts.PlayerModule):GetControls()";
        world.eval(&format!("{get} {what}"))
    };
    ask("controls:Disable()");
    world.push(stick(Stick::Left, 0.0, 1.0));
    world.frames(10);
    assert!(length(moved(&world, 30)) < 0.01);
    ask("controls:Enable()");
    world.frames(30);
    assert!(length(moved(&world, 30)) > 7.0);
    assert_eq!(ask("print(controls:GetMoveVector())"), ["0, 0, -1"]);
}

#[test]
fn fingers_open_the_panel_of_tools_and_drag_one_into_the_row() {
    let world = on_a_phone();
    world.eval(
        r#"
        for index = 1, 14 do
            local tool = Instance.new("Tool")
            tool.Name, tool.RequiresHandle = "T" .. index, false
            tool.Parent = game.Players.LocalPlayer.Backpack
        end
        "#,
    );
    world.frames(3);
    let at = |path: &str| -> [f32; 2] {
        let told = world.eval(&format!(
            "local b = game.CoreGui.DefaultTools.{path}
            local at = b.AbsolutePosition + b.AbsoluteSize / 2 + game:GetService('GuiService'):GetGuiInset()
            print(at.X) print(at.Y)"
        ));
        [told[0].parse().unwrap(), told[1].parse().unwrap()]
    };
    let shows = |what: &str| {
        let gui = "local gui = game.CoreGui.DefaultTools";
        world.eval(&format!("{gui} print({what})")).join(" ")
    };
    assert_eq!(shows("gui.Panel.Visible"), "false");
    let [x, y] = at("Bar.More");
    world.push(touch(1, TouchPhase::Began, x, y));
    world.frames(2);
    world.push(touch(1, TouchPhase::Ended, x, y));
    world.frames(3);
    assert_eq!(shows("gui.Panel.Visible"), "true");
    let first = "gui.Bar['1'].Title.Text, gui.Panel.List.Spare1.Title.Text";
    let was = shows(first);
    let (from, to) = (at("Panel.List.Spare1"), at("Bar['1']"));
    // At once it scrolls, and after a rest it drags.
    for (rest, changes) in [(2, false), (30, true)] {
        world.push(touch(2, TouchPhase::Began, from[0], from[1]));
        world.frames(rest);
        for share in [0.3, 0.7, 1.0] {
            let on = [0, 1].map(|i| from[i] + (to[i] - from[i]) * share);
            world.push(touch(2, TouchPhase::Moved, on[0], on[1]));
            world.frames(2);
        }
        world.push(touch(2, TouchPhase::Ended, to[0], to[1]));
        world.frames(5);
        assert_eq!(shows(first) != was, changes, "{} {was}", shows(first));
        assert_eq!(shows("gui.Panel.List.ScrollingEnabled"), "true");
    }
    let mut both: Vec<&str> = was.split(' ').collect();
    both.reverse();
    assert_eq!(shows(first), both.join(" "));
}

#[test]
fn the_row_of_tools_leaves_the_touch_controls_clear() {
    let world = on_a_phone();
    world.eval(
        r#"
        for index = 1, 14 do
            local tool = Instance.new("Tool")
            tool.Name, tool.RequiresHandle = "T" .. index, false
            tool.Parent = game.Players.LocalPlayer.Backpack
        end
        "#,
    );
    // Its places, how far it is from either side, and how far over the bottom.
    let row = |size: [f32; 2]| -> [f32; 4] {
        world.runtime.set_viewport_size(size);
        world.frames(3);
        let told = world.eval(
            r#"
            local bar = game.CoreGui.DefaultTools.Bar
            local screen = workspace.CurrentCamera.ViewportSize
            local corner = bar.AbsolutePosition + game:GetService("GuiService"):GetGuiInset()
            local far = corner + bar.AbsoluteSize
            local places = 0
            for _, slot in bar:GetChildren() do
                if tonumber(slot.Name) and slot.Visible then
                    places += 1
                end
            end
            print(places) print(corner.X) print(screen.X - far.X) print(screen.Y - far.Y)
            "#,
        );
        std::array::from_fn(|i| told[i].parse().unwrap())
    };
    // A phone on its side: between the thumbstick and the jump button.
    let [places, left, right, bottom] = row([844.0, 390.0]);
    assert!(places >= 5.0 && left >= 105.0 && right >= 105.0, "{left}");
    assert_eq!(bottom, 5.0);
    // Upright, too few would fit there, and the row is over them.
    let [places, left, right, bottom] = row([390.0, 844.0]);
    assert!(places >= 5.0 && left >= 0.0 && right >= 0.0, "{left}");
    assert!(bottom >= 105.0, "{bottom}");
    // Keys and a mouse take nothing of the screen.
    world.push(InputEvent::Devices(Devices {
        keyboard: true,
        mouse: false,
        touch: true,
        touch_screen: true,
        accelerometer: false,
        gyroscope: false,
    }));
    world.key(Key::W, true);
    world.key(Key::W, false);
    let [_, left, _, bottom] = row([390.0, 844.0]);
    assert!(left < 105.0 && bottom == 5.0, "{left} {bottom}");
}

#[test]
fn the_gamepads_pointer_is_drawn_while_it_is_shown() {
    let world = with_pad();
    let shown = r#"
        local cursor = game.CoreGui:FindFirstChild("DefaultCursor")
        local at = game:GetService("UserInputService"):GetMouseLocation()
        local ring = cursor and cursor.Ring
        print(cursor and cursor.Enabled, ring and ring.Position == UDim2.fromOffset(at.X, at.Y))
    "#;
    world.frames(2);
    assert_eq!(world.eval(shown), ["nil nil"]);
    world.eval(r#"game:GetService("GamepadService"):EnableGamepadCursor()"#);
    world.push(stick(Stick::Left, 0.5, 0.0));
    world.frames(5);
    assert_eq!(world.eval(shown), ["true true"]);
    world.eval(r#"game:GetService("GamepadService"):DisableGamepadCursor()"#);
    world.frames(2);
    assert_eq!(world.eval(shown), ["false true"]);
}
