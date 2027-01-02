//! `ContextActionService`, the input action system and the mouse as an object.

use crate::support::{World, STEP};
use placewright_core::input::{PadButton, PadKind, TouchPhase};
use placewright_core::world::{Filter, PartHit, PartWorld};
use placewright_core::{DataModel, InstanceId};
use placewright_script::{InputEvent, Key, MouseButton};

#[test]
fn the_action_bound_last_hears_an_input_first_and_may_pass_it_on() {
    let world = World::played();
    world.run(
        r#"
        _G.CAS = game:GetService("ContextActionService")
        local function says(result)
            return function(name, state, input)
                print(name, state.Name, input.KeyCode.Name)
                return result
            end
        end
        _G.CAS:BindAction("low", says(nil), false, Enum.KeyCode.E)
        _G.CAS:BindAction("high", says(Enum.ContextActionResult.Pass), false, Enum.KeyCode.E, Enum.KeyCode.Q)
        _G.CAS:BindActionAtPriority("last", says(nil), false, 10, Enum.KeyCode.E)
        game:GetService("UserInputService").InputBegan:Connect(function(i, processed)
            print("service", i.KeyCode.Name, processed)
        end)
        "#,
    );
    world.frame(&[InputEvent::KeyDown(Key::E), InputEvent::KeyDown(Key::Q)]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "high Begin E",
            "low Begin E",
            "service E true",
            "high Begin Q",
            "service Q false",
        ]
    );
    // One that is unbound while its key is held is cancelled.
    world.clear();
    world.run(
        r#"_G.CAS:UnbindAction("low") print(_G.CAS:GetBoundActionInfo("high").inputTypes[2].Name)"#,
    );
    assert_eq!(world.lines()[0], "low Cancel None");
    assert_eq!(world.lines()[1], "Q");
    world.assert_no_errors();
}

#[test]
fn a_bound_action_gets_a_button_on_a_touch_screen() {
    let world = World::played();
    world.frame(&[InputEvent::Devices(placewright_core::input::Devices {
        keyboard: false,
        mouse: false,
        touch: true,
        touch_screen: true,
        accelerometer: false,
        gyroscope: false,
    })]);
    world.run(
        r#"
        _G.CAS = game:GetService("ContextActionService")
        _G.CAS:BindAction("Open", function(name, state, input)
            print(name, state.Name, input.UserInputType.Name)
        end, true, Enum.KeyCode.E)
        _G.CAS:SetTitle("Open", "Go")
        _G.CAS:SetPosition("Open", UDim2.fromOffset(20, 20))
        _G.button = _G.CAS:GetButton("Open")
        print(_G.button.ClassName, _G.button.ActionTitle.Text)
        "#,
    );
    world.frame(&[]);
    world.run("local p, s = _G.button.AbsolutePosition, _G.button.AbsoluteSize print(p.X + s.X / 2, p.Y + s.Y / 2)");
    let lines = world.lines();
    assert_eq!(lines[0], "ImageButton Go");
    let at: Vec<f32> = lines[1].split(' ').map(|n| n.parse().unwrap()).collect();
    world.clear();
    for phase in [TouchPhase::Began, TouchPhase::Ended] {
        world.frame(&[InputEvent::Touch {
            id: 1,
            phase,
            position: [at[0], at[1] + 58.0],
        }]);
    }
    world.assert_no_errors();
    assert_eq!(world.lines(), ["Open Begin Touch", "Open End Touch"]);
}

#[test]
fn an_input_action_says_what_its_bindings_do() {
    let world = World::played();
    world.run(
        r#"
        local context = Instance.new("InputContext")
        local function action(name, kind)
            local a = Instance.new("InputAction")
            a.Name, a.Type, a.Parent = name, kind, context
            a.StateChanged:Connect(function(v) print(name, v) end)
            return a
        end
        _G.jump = action("Jump", Enum.InputActionType.Bool)
        _G.jump.Pressed:Connect(function() print("pressed") end)
        _G.jump.Released:Connect(function() print("released") end)
        for _, key in { Enum.KeyCode.Space, Enum.KeyCode.ButtonA } do
            local b = Instance.new("InputBinding")
            b.KeyCode, b.Parent = key, _G.jump
        end
        _G.walk = action("Walk", Enum.InputActionType.Direction2D)
        local b = Instance.new("InputBinding")
        b.Up, b.Left, b.Right = Enum.KeyCode.W, Enum.KeyCode.A, Enum.KeyCode.D
        b.Parent = _G.walk
        context.Parent = game:GetService("Players").LocalPlayer.PlayerGui
        _G.ctx = context
        "#,
    );
    world.frame(&[
        InputEvent::PadConnected {
            pad: 0,
            kind: PadKind::Plain,
            rumble: false,
        },
        InputEvent::KeyDown(Key::Space),
        InputEvent::KeyDown(Key::W),
    ]);
    world.run("print(_G.jump:GetState(), _G.walk:GetState())");
    // Two bindings of one action: it is let go of when both are.
    world.frame(&[
        InputEvent::PadButton {
            pad: 0,
            button: PadButton::A,
            value: 1.0,
        },
        InputEvent::KeyUp(Key::Space),
        InputEvent::KeyUp(Key::W),
    ]);
    world.run("_G.ctx.Enabled = false print(_G.jump:GetState())");
    world.assert_no_errors();
    let lines = world.lines();
    assert_eq!(
        lines,
        [
            "pressed",
            "Jump true",
            "Walk 0, 1",
            "true 0, 1",
            "Walk 0, 0",
            "false",
            "released",
            "Jump false",
        ]
    );
}

/// A floor at height 0, which is one part.
struct Floor(InstanceId);

impl PartWorld for Floor {
    fn cast(
        &self,
        _: &DataModel,
        origin: [f32; 3],
        direction: [f32; 3],
        filter: &Filter,
    ) -> Option<PartHit> {
        let share = -origin[1] / direction[1];
        if (filter.skip)(self.0) || !(0.0..=1.0).contains(&share) {
            return None;
        }
        let point = [0, 1, 2].map(|i| origin[i] + direction[i] * share);
        let long = direction.iter().map(|n| n * n).sum::<f32>().sqrt();
        Some(PartHit {
            part: self.0,
            material: None,
            distance: share * long,
            point,
            normal: [0.0, 1.0, 0.0],
        })
    }
}

/// As in Studio: whether the game gets the end of a click goes by where that is, and not by
/// where the click began.
#[test]
fn the_game_gets_the_end_of_a_click_by_where_it_is() {
    let world = World::played();
    world.run(
        r#"
        local player = game:GetService("Players").LocalPlayer
        local screen = Instance.new("ScreenGui")
        local frame = Instance.new("Frame")
        frame.Active = true
        frame.Size = UDim2.fromOffset(200, 200)
        frame.Parent = screen
        screen.Parent = player.PlayerGui
        frame.InputEnded:Connect(function(input)
            if input.UserInputType == Enum.UserInputType.MouseButton1 then
                print("frame")
            end
        end)
        local mouse = player:GetMouse()
        for _, name in { "Button1Down", "Button1Up" } do
            mouse[name]:Connect(function() print(name) end)
        end
        local service = game:GetService("UserInputService")
        for _, name in { "InputBegan", "InputEnded" } do
            service[name]:Connect(function(input, processed)
                if input.UserInputType == Enum.UserInputType.MouseButton1 then
                    print(name, processed)
                end
            end)
        end
        "#,
    );
    world.runtime.render_step(STEP);
    let to = |x: f32| InputEvent::MouseMove {
        position: [x, 100.0],
        delta: [0.0; 2],
    };
    let down = InputEvent::MouseButtonDown(MouseButton::Left);
    let up = InputEvent::MouseButtonUp(MouseButton::Left);
    world.frame(&[to(100.0), down, to(500.0), up]);
    let mut lines = world.lines();
    lines.sort();
    let began_on_it = ["Button1Up", "InputBegan true", "InputEnded false", "frame"];
    assert_eq!(lines, began_on_it);
    world.frame(&[down, to(100.0), up]);
    let mut lines = world.lines().split_off(4);
    lines.sort();
    let ended_on_it = [
        "Button1Down",
        "InputBegan false",
        "InputEnded true",
        "frame",
    ];
    assert_eq!(lines, ended_on_it);
    world.assert_no_errors();
}

#[test]
fn the_mouse_says_what_it_points_at_and_what_is_done_with_it() {
    let world = World::played();
    let floor = world.add("Part", "Floor", world.service("Workspace"));
    world.runtime.set_world(std::rc::Rc::new(Floor(floor)));
    world.run(
        r#"
        workspace.CurrentCamera.CFrame = CFrame.lookAt(Vector3.new(0, 10, 0), Vector3.new(0, 0, -10))
        _G.mouse = game:GetService("Players").LocalPlayer:GetMouse()
        for _, name in { "Button1Down", "Button1Up", "Button2Down", "Move", "WheelForward", "KeyDown" } do
            _G.mouse[name]:Connect(function(key) print(name, key) end)
        end
        "#,
    );
    world.frame(&[
        InputEvent::MouseMove {
            position: [400.0, 300.0],
            delta: [1.0, 0.0],
        },
        InputEvent::MouseButtonDown(MouseButton::Left),
        InputEvent::MouseButtonUp(MouseButton::Left),
        InputEvent::MouseWheel(1.0),
        InputEvent::KeyDown(Key::E),
    ]);
    world.run(
        r#"
        local p = _G.mouse.Hit.Position
        print(_G.mouse.Target, _G.mouse.TargetSurface.Name, math.round(p.X), math.round(p.Y), math.round(p.Z))
        print(_G.mouse.X, _G.mouse.Y, _G.mouse.ViewSizeX, _G.mouse.ViewSizeY, _G.mouse.Origin.Position, _G.mouse.ClassName)
        _G.mouse.TargetFilter = workspace
        print(_G.mouse.Target, math.round(_G.mouse.Hit.Position.Magnitude), math.round(_G.mouse.UnitRay.Direction.Magnitude))
        print(_G.mouse == game:GetService("Players").LocalPlayer:GetMouse(), _G.mouse.hit == _G.mouse.Hit)
        "#,
    );
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "Move nil",
            "Button1Down nil",
            "Button1Up nil",
            "WheelForward nil",
            "KeyDown e",
            "Floor Top 0 0 -10",
            "400 242 800 600 0, 10, 0 PlayerMouse",
            "nil 993 1",
            "true true",
        ]
    );
    world.runtime.render_step(STEP);
}
