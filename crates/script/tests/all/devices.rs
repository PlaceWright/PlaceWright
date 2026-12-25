//! Fingers, gamepads and what else a player has, as `UserInputService`, `GuiService` and
//! `HapticService` tell of them.

mod support;

use placewright_core::input::{Devices, Motion, PadButton, PadKind, Rumble, Stick, TouchPhase};
use placewright_script::{InputEvent, Key};
use support::{World, STEP};

const SHOW: &str = r#"
    _G.UIS = game:GetService("UserInputService")
    local function show(tag)
        return function(input, processed)
            print(tag, input.KeyCode.Name, input.UserInputType.Name, input.UserInputState.Name,
                input.Position, input.Delta, processed)
        end
    end
    _G.UIS.InputBegan:Connect(show("began"))
    _G.UIS.InputChanged:Connect(show("changed"))
    _G.UIS.InputEnded:Connect(show("ended"))
"#;

fn touch(id: u64, phase: TouchPhase, x: f32, y: f32) -> InputEvent {
    InputEvent::Touch {
        id,
        phase,
        position: [x, y],
    }
}

fn pad(kind: PadKind) -> InputEvent {
    InputEvent::PadConnected {
        pad: 0,
        kind,
        rumble: true,
    }
}

fn press(button: PadButton, value: f32) -> InputEvent {
    InputEvent::PadButton {
        pad: 0,
        button,
        value,
    }
}

fn stick(stick: Stick, x: f32, y: f32) -> InputEvent {
    InputEvent::PadStick {
        pad: 0,
        stick,
        position: [x, y],
    }
}

#[test]
fn a_finger_is_one_object_from_its_beginning_to_its_end() {
    let world = World::played();
    world.run(SHOW);
    world.run(
        r#"
        _G.UIS.TouchStarted:Connect(function(t) _G.first = t print("started") end)
        _G.UIS.TouchMoved:Connect(function(t) print("moved", t == _G.first) end)
        _G.UIS.TouchEnded:Connect(function(t) print("touch ended", t == _G.first) end)
        _G.UIS.TouchTap:Connect(function(at, p) print("tap", #at, at[1], p) end)
        _G.UIS.TouchTapInWorld:Connect(function(at, p) print("in world", at, p) end)
        _G.UIS.LastInputTypeChanged:Connect(function(t) print("last", t.Name) end)
        "#,
    );
    world.frame(&[touch(7, TouchPhase::Began, 100.0, 158.0)]);
    world.frame(&[touch(7, TouchPhase::Moved, 103.0, 160.0)]);
    world.frame(&[touch(7, TouchPhase::Ended, 103.0, 160.0)]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "last Touch",
            "began None Touch Begin 100, 100, 0 0, 0, 0 false",
            "started",
            "changed None Touch Change 103, 102, 0 3, 2, 0 false",
            "moved true",
            "ended None Touch End 103, 102, 0 0, 0, 0 false",
            "touch ended true",
            "tap 1 100, 100 false",
            "in world 100, 100 false",
        ]
    );
}

#[test]
fn two_fingers_pinch_and_one_pans() {
    let world = World::played();
    world.run(
        r#"
        _G.UIS = game:GetService("UserInputService")
        _G.UIS.TouchPinch:Connect(function(at, scale, _, state) print("pinch", #at, scale, state.Name) end)
        _G.UIS.TouchPan:Connect(function(at, by, _, state) print("pan", #at, by, state.Name) end)
        "#,
    );
    world.frame(&[
        touch(1, TouchPhase::Began, 300.0, 300.0),
        touch(2, TouchPhase::Began, 400.0, 300.0),
    ]);
    world.frame(&[touch(2, TouchPhase::Moved, 500.0, 300.0)]);
    world.frame(&[
        touch(1, TouchPhase::Ended, 300.0, 300.0),
        touch(2, TouchPhase::Cancelled, 500.0, 300.0),
    ]);
    world.assert_no_errors();
    let lines = world.lines();
    assert!(lines.contains(&"pinch 2 2 Begin".to_owned()), "{lines:?}");
    world.clear();
    world.frame(&[touch(3, TouchPhase::Began, 300.0, 300.0)]);
    world.frame(&[touch(3, TouchPhase::Moved, 340.0, 300.0)]);
    world.frame(&[touch(3, TouchPhase::Ended, 340.0, 300.0)]);
    let lines = world.lines();
    assert_eq!(lines.first().map(String::as_str), Some("pan 1 40, 0 Begin"));
    assert_eq!(lines.last().map(String::as_str), Some("pan 1 40, 0 End"));
}

#[test]
fn a_gamepad_is_told_of_when_it_comes_and_read_while_it_is_there() {
    let world = World::played();
    world.run(SHOW);
    world.run(
        r#"
        _G.UIS.GamepadConnected:Connect(function(n) print("connected", n.Name) end)
        _G.UIS.GamepadDisconnected:Connect(function(n) print("disconnected", n.Name) end)
        print(_G.UIS.GamepadEnabled, #_G.UIS:GetConnectedGamepads(), _G.UIS.PreferredInput.Name)
        "#,
    );
    world.frame(&[pad(PadKind::Xbox)]);
    world.frame(&[
        press(PadButton::A, 1.0),
        press(PadButton::L2, 0.5),
        stick(Stick::Left, 0.05, 0.02),
        stick(Stick::Right, 0.0, 1.0),
    ]);
    world.run(
        r#"
        local One = Enum.UserInputType.Gamepad1
        print(_G.UIS.GamepadEnabled, _G.UIS.PreferredInput.Name, _G.UIS:GetGamepadConnected(One),
            _G.UIS:IsGamepadButtonDown(One, Enum.KeyCode.ButtonA),
            _G.UIS:IsGamepadButtonDown(One, Enum.KeyCode.ButtonB),
            _G.UIS:GamepadSupports(One, Enum.KeyCode.Thumbstick1), #_G.UIS:GetGamepadState(One) > 10,
            _G.UIS:GetLastInputType().Name, _G.UIS:GetStringForKeyCode(Enum.KeyCode.ButtonA))
        "#,
    );
    world.frame(&[press(PadButton::A, 0.0), InputEvent::PadDisconnected(0)]);
    world.run("print(_G.UIS.GamepadEnabled, #_G.UIS:GetConnectedGamepads())");
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "false 0 KeyboardAndMouse",
            "connected Gamepad1",
            "began ButtonA Gamepad1 Begin 0, 0, 1 0, 0, 1 false",
            "began ButtonL2 Gamepad1 Begin 0, 0, 0.5 0, 0, 0.5 false",
            "changed Thumbstick2 Gamepad1 Change 0, 1, 0 0, 1, 0 false",
            "true Gamepad true true false true true Gamepad1 ButtonA",
            "ended ButtonA Gamepad1 End 0, 0, 0 0, 0, -1 false",
            "ended ButtonL2 Gamepad1 End 0, 0, 0 0, 0, -0.5 false",
            "changed Thumbstick2 Gamepad1 Change 0, 0, 0 0, -1, 0 false",
            "disconnected Gamepad1",
            "false 0",
        ]
    );
}

#[test]
fn what_a_phone_has_is_said_and_its_sensors_are_read() {
    let world = World::played();
    world.run(
        r#"
        _G.UIS = game:GetService("UserInputService")
        _G.UIS.DeviceGravityChanged:Connect(function(g) print("gravity", g.Position, g.UserInputType.Name) end)
        print(_G.UIS.TouchEnabled, _G.UIS.KeyboardEnabled, _G.UIS.AccelerometerEnabled, _G.UIS.VREnabled, game:GetService("VRService").VREnabled)
        "#,
    );
    world.frame(&[
        InputEvent::Devices(Devices {
            keyboard: false,
            mouse: false,
            touch: true,
            touch_screen: true,
            accelerometer: true,
            gyroscope: true,
        }),
        InputEvent::Motion(Motion::Gravity([0.0, -9.75, 0.5])),
        InputEvent::ScreenKeyboard(Some([0.0, 400.0, 800.0, 200.0])),
    ]);
    world.run(
        r#"
        print(_G.UIS.TouchEnabled, _G.UIS.KeyboardEnabled, _G.UIS.AccelerometerEnabled, _G.UIS.PreferredInput.Name)
        print(_G.UIS.OnScreenKeyboardVisible, _G.UIS.OnScreenKeyboardSize, _G.UIS.OnScreenKeyboardPosition)
        "#,
    );
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "false true false false false",
            "gravity 0, -9.75, 0.5 Accelerometer",
            "true false true Touch",
            "true 800, 200 0, 400",
        ]
    );
}

#[test]
fn the_selection_goes_about_with_a_gamepad() {
    let world = World::played();
    world.run(
        r#"
        local Players = game:GetService("Players")
        _G.GuiService = game:GetService("GuiService")
        local screen = Instance.new("ScreenGui")
        for i = 1, 3 do
            local b = Instance.new("TextButton")
            b.Name = "B" .. i
            b.Position = UDim2.fromOffset(20, 60 * i)
            b.Size = UDim2.fromOffset(100, 40)
            b.Activated:Connect(function(input) print("activated", b.Name, input.KeyCode.Name) end)
            b.SelectionGained:Connect(function(way) print("gained", b.Name, way) end)
            b.SelectionLost:Connect(function() print("lost", b.Name) end)
            b.Parent = screen
        end
        screen.Parent = Players.LocalPlayer.PlayerGui
        game:GetService("UserInputService").InputBegan:Connect(function(input, processed)
            print(input.KeyCode.Name, processed)
        end)
        "#,
    );
    world.frame(&[pad(PadKind::Plain)]);
    world.frame(&[press(PadButton::Select, 1.0), press(PadButton::Select, 0.0)]);
    world.frame(&[press(PadButton::Down, 1.0), press(PadButton::Down, 0.0)]);
    world.frame(&[press(PadButton::A, 1.0)]);
    world.frame(&[press(PadButton::A, 0.0)]);
    world.run("print(_G.GuiService.SelectedObject) _G.GuiService.SelectedObject = nil");
    world.runtime.render_step(STEP);
    world.assert_no_errors();
    let lines = world.lines();
    let way = |line: &str| line.replace("Enum.GuiNavigationDirection.", "");
    let lines: Vec<String> = lines.iter().map(|line| way(line)).collect();
    assert_eq!(
        lines,
        [
            "gained B1 None",
            "ButtonSelect true",
            "lost B1",
            "gained B2 Down",
            "DPadDown true",
            "ButtonA true",
            "activated B2 ButtonA",
            "B2",
            "lost B2",
        ]
    );
}

#[test]
fn a_stick_that_is_held_goes_on_choosing() {
    let world = World::played();
    world.run(
        r#"
        _G.GuiService = game:GetService("GuiService")
        local screen = Instance.new("ScreenGui")
        for i = 1, 5 do
            local b = Instance.new("TextButton")
            b.Name = "B" .. i
            b.Position = UDim2.fromOffset(20, 60 * i)
            b.Size = UDim2.fromOffset(100, 40)
            b.Parent = screen
        end
        screen.Parent = game:GetService("Players").LocalPlayer.PlayerGui
        _G.GuiService:Select(screen)
        "#,
    );
    world.frame(&[pad(PadKind::Plain), stick(Stick::Left, 0.0, -1.0)]);
    world.run("print(_G.GuiService.SelectedObject)");
    for _ in 0..40 {
        world.frame(&[]);
    }
    world.run("print(_G.GuiService.SelectedObject)");
    world.assert_no_errors();
    let lines = world.lines();
    assert_eq!(lines[0], "B2");
    assert!(["B4", "B5"].contains(&lines[1].as_str()), "{lines:?}");
}

#[test]
fn a_motor_runs_until_it_is_told_not_to() {
    let world = World::played();
    world.frame(&[pad(PadKind::Xbox)]);
    world.run(
        r#"
        local Haptics = game:GetService("HapticService")
        local One, Large = Enum.UserInputType.Gamepad1, Enum.VibrationMotor.Large
        print(Haptics:IsVibrationSupported(One), Haptics:IsVibrationSupported(Enum.UserInputType.Gamepad2))
        Haptics:SetMotor(One, Large, 0.5)
        print(Haptics:GetMotor(One, Large))
        "#,
    );
    world.frame(&[]);
    world.assert_no_errors();
    assert_eq!(world.lines(), ["true false", "0.5"]);
    let told = world.runtime.take_rumble();
    let half = Rumble {
        pad: 0,
        motors: [0.5, 0.0, 0.0, 0.0],
    };
    assert_eq!(told, [half]);
    assert_eq!(world.runtime.take_rumble(), []);
}

#[test]
fn a_player_who_does_nothing_is_idle_after_two_minutes() {
    let world = World::played();
    world.run(
        r#"game:GetService("Players").LocalPlayer.Idled:Connect(function(t) print(math.round(t)) end)"#,
    );
    for _ in 0..151 {
        world.runtime.render_step(1.0);
    }
    assert_eq!(world.lines(), ["120", "150"]);
    world.frame(&[InputEvent::KeyDown(Key::W)]);
    world.runtime.render_step(100.0);
    assert_eq!(world.lines().len(), 2);
}
