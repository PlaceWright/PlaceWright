//! The keyboard and the mouse: events pushed by the host reach scripts through
//! `UserInputService` at the start of a frame.

mod support;

use placewright_core::input::{PadButton, PadKind};
use placewright_script::{InputEvent, Key, MouseBehavior, MouseButton};
use support::{World, STEP};

/// Prints every input event: key, type, state, position, movement and the flag.
const SHOW: &str = r#"
    local UIS = game:GetService("UserInputService")
    local function show(tag)
        return function(input, processed)
            print(tag, input.KeyCode.Name, input.UserInputType.Name, input.UserInputState.Name,
                input.Position, input.Delta, processed)
        end
    end
    UIS.InputBegan:Connect(show("began"))
    UIS.InputChanged:Connect(show("changed"))
    UIS.InputEnded:Connect(show("ended"))
"#;

fn moved(x: f32, y: f32, dx: f32, dy: f32) -> InputEvent {
    InputEvent::MouseMove {
        position: [x, y],
        delta: [dx, dy],
    }
}

fn push_all(world: &World, events: &[InputEvent]) {
    for event in events {
        world.runtime.push_input(*event);
    }
}

fn the_hosts_menu_releases_what_is_held_and_tells_scripts(world: World) {
    world.run(SHOW);
    world.run(
        r#"
        local Gui = game:GetService("GuiService")
        Settings = UserSettings():GetService("UserGameSettings")
        Settings.FullscreenChanged:Connect(function(is) print("fullscreen", is, Settings:InFullScreen()) end)
        Gui.MenuOpened:Connect(function() print("opened", Gui.MenuIsOpen) end)
        Gui.MenuClosed:Connect(function() print("closed", Gui.MenuIsOpen) end)
        print(Gui.MenuIsOpen, Settings:InFullScreen())
    "#,
    );
    let pad = |value| InputEvent::PadButton {
        pad: 0,
        button: PadButton::X,
        value,
    };
    let kind = PadKind::Plain;
    let connected = InputEvent::PadConnected {
        pad: 0,
        kind,
        rumble: false,
    };
    frame(&world, &[connected, InputEvent::KeyDown(Key::W), pad(1.0)]);
    world.clear();
    frame(&world, &[InputEvent::Menu(true), InputEvent::Menu(true)]);
    assert_eq!(
        world.lines(),
        [
            "ended W Keyboard End 0, 0, 0 0, 0, 0 false",
            "ended ButtonX Gamepad1 End 0, 0, 0 0, 0, -1 false",
            "opened true",
        ]
    );
    world.clear();
    // Its real release says nothing more, and the window filling the screen is told once.
    frame(
        &world,
        &[
            InputEvent::KeyUp(Key::W),
            pad(0.0),
            InputEvent::Menu(false),
            InputEvent::Fullscreen(true),
            InputEvent::Fullscreen(true),
        ],
    );
    assert_eq!(world.lines(), ["closed false", "fullscreen true true"]);
}

fn the_top_bar_begins_after_the_hosts_buttons(world: World) {
    world.runtime.set_viewport_size([800.0, 600.0]);
    let ask = r#"
        local Gui = game:GetService("GuiService")
        print(Gui.TopbarInset.Min, Gui.TopbarInset.Max)
        print(Gui:GetInsetArea(Enum.ScreenInsets.TopbarSafeInsets).Min)
        print(Gui:GetInsetArea(Enum.ScreenInsets.CoreUISafeInsets).Min)
    "#;
    world.run(ask);
    assert_eq!(world.lines(), ["0, 0 800, 58", "0, -58", "0, 0"]);
    world.clear();
    world.runtime.take_of_bar(64.0);
    world.run(ask);
    assert_eq!(world.lines(), ["64, 0 800, 58", "64, -58", "0, 0"]);
}

fn frame(world: &World, events: &[InputEvent]) {
    push_all(world, events);
    world.runtime.render_step(STEP);
}

fn a_script_prints_key_and_mouse_events(world: World) {
    world.run(SHOW);
    push_all(
        &world,
        &[
            InputEvent::KeyDown(Key::W),
            moved(120.0, 80.0, 5.0, -3.0),
            InputEvent::MouseButtonDown(MouseButton::Left),
            InputEvent::MouseWheel(1.0),
            InputEvent::MouseButtonUp(MouseButton::Left),
            InputEvent::MouseButtonDown(MouseButton::Right),
            InputEvent::KeyUp(Key::W),
        ],
    );
    // Nothing is delivered until the frame begins, and a step is not a frame.
    world.steps(2);
    assert_eq!(world.lines(), Vec::<String>::new());

    world.runtime.render_step(STEP);
    assert_eq!(
        world.lines(),
        [
            "began W Keyboard Begin 0, 0, 0 0, 0, 0 false",
            "changed None MouseMovement Change 120, 22, 0 5, -3, 0 false",
            "began None MouseButton1 Begin 120, 22, 0 0, 0, 0 false",
            "changed None MouseWheel Change 120, 22, 1 0, 0, 0 false",
            "ended None MouseButton1 End 120, 22, 0 0, 0, 0 false",
            "began None MouseButton2 Begin 120, 22, 0 0, 0, 0 false",
            "ended W Keyboard End 0, 0, 0 0, 0, 0 false",
        ]
    );
    world.assert_no_errors();

    // Each event is delivered once.
    world.clear();
    world.runtime.render_step(STEP);
    assert_eq!(world.lines(), Vec::<String>::new());
}

#[test]
fn a_script_prints_key_and_mouse_events_when_signals_are_deferred() {
    a_script_prints_key_and_mouse_events(World::new());
}

#[test]
fn a_script_prints_key_and_mouse_events_when_signals_are_immediate() {
    a_script_prints_key_and_mouse_events(World::immediate());
}

#[test]
fn is_key_down_and_is_mouse_button_pressed_track_what_is_held() {
    let world = World::new();
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        function _G.held()
            print(UIS:IsKeyDown(Enum.KeyCode.W), UIS:IsKeyDown(Enum.KeyCode.A),
                UIS:IsMouseButtonPressed(Enum.UserInputType.MouseButton1),
                UIS:IsMouseButtonPressed(Enum.UserInputType.MouseButton2))
        end
        _G.held()
    "#,
    );
    world.runtime.push_input(InputEvent::KeyDown(Key::W));
    world
        .runtime
        .push_input(InputEvent::MouseButtonDown(MouseButton::Right));
    // Pushed and not yet delivered: scripts still see the old state.
    world.run("_G.held()");
    world.runtime.render_step(STEP);
    world.run("_G.held()");
    frame(
        &world,
        &[InputEvent::KeyDown(Key::A), InputEvent::KeyUp(Key::W)],
    );
    world.run("_G.held()");
    frame(
        &world,
        &[
            InputEvent::KeyUp(Key::A),
            InputEvent::MouseButtonUp(MouseButton::Right),
            InputEvent::MouseButtonDown(MouseButton::Left),
        ],
    );
    world.run("_G.held()");
    assert_eq!(
        world.lines(),
        [
            "false false false false",
            "false false false false",
            "true false false true",
            "false true false true",
            "false false true false",
        ]
    );
    world.assert_no_errors();
}

#[test]
fn a_key_pressed_and_released_in_one_frame_is_down_while_its_listener_runs() {
    for world in [World::new(), World::immediate()] {
        world.run(
            r#"
            local UIS = game:GetService("UserInputService")
            UIS.InputBegan:Connect(function(input)
                print("began", input.UserInputState.Name, UIS:IsKeyDown(input.KeyCode))
            end)
            UIS.InputEnded:Connect(function(input)
                print("ended", input.UserInputState.Name, UIS:IsKeyDown(input.KeyCode))
            end)
        "#,
        );
        frame(
            &world,
            &[InputEvent::KeyDown(Key::D), InputEvent::KeyUp(Key::D)],
        );
        assert_eq!(world.lines(), ["began Begin true", "ended End false"]);
        world.assert_no_errors();
    }
}

#[test]
fn a_repeated_key_down_and_an_unmatched_key_up_are_ignored() {
    let world = World::new();
    world.run(SHOW);
    frame(
        &world,
        &[
            InputEvent::KeyUp(Key::S),
            InputEvent::KeyDown(Key::S),
            InputEvent::KeyDown(Key::S),
            InputEvent::MouseButtonUp(MouseButton::Middle),
        ],
    );
    frame(&world, &[InputEvent::KeyDown(Key::S)]);
    assert_eq!(
        world.lines(),
        ["began S Keyboard Begin 0, 0, 0 0, 0, 0 false"]
    );
}

#[test]
fn losing_focus_releases_every_key_and_button_held() {
    let world = World::new();
    world.run(SHOW);
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        UIS.WindowFocusReleased:Connect(function()
            print("released", UIS:IsKeyDown(Enum.KeyCode.W), #UIS:GetKeysPressed())
        end)
        UIS.WindowFocused:Connect(function() print("focused") end)
    "#,
    );
    frame(
        &world,
        &[
            moved(10.0, 20.0, 0.0, 0.0),
            InputEvent::KeyDown(Key::W),
            InputEvent::KeyDown(Key::LeftShift),
            InputEvent::MouseButtonDown(MouseButton::Left),
        ],
    );
    world.clear();
    frame(&world, &[InputEvent::FocusLost]);
    assert_eq!(
        world.lines(),
        [
            "ended W Keyboard End 0, 0, 0 0, 0, 0 false",
            "ended LeftShift Keyboard End 0, 0, 0 0, 0, 0 false",
            "ended None MouseButton1 End 10, -38, 0 0, 0, 0 false",
            "released false 0",
        ]
    );
    // The keys came up with the focus: their real release says nothing more.
    world.clear();
    frame(
        &world,
        &[
            InputEvent::FocusGained,
            InputEvent::KeyUp(Key::W),
            InputEvent::KeyUp(Key::LeftShift),
        ],
    );
    assert_eq!(world.lines(), ["focused"]);
    world.assert_no_errors();
}

#[test]
fn the_mouse_delta_is_the_frames_movement_and_only_while_the_mouse_is_locked() {
    let world = World::new();
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        function _G.mouse() print(UIS:GetMouseDelta(), UIS:GetMouseLocation()) end
        function _G.lock(how) UIS.MouseBehavior = how end
    "#,
    );
    frame(&world, &[moved(30.0, 40.0, 3.0, 4.0)]);
    world.run("_G.mouse()");
    world.run("_G.lock(Enum.MouseBehavior.LockCenter)");
    world.run("_G.mouse()");
    frame(
        &world,
        &[moved(30.0, 40.0, 2.0, 1.0), moved(30.0, 40.0, -5.0, 0.5)],
    );
    world.run("_G.mouse()");
    // A frame without movement has none.
    frame(&world, &[]);
    world.run("_G.mouse()");
    assert_eq!(
        world.lines(),
        [
            "0, 0 30, 40",
            "3, 4 30, 40",
            "-3, 1.5 30, 40",
            "0, 0 30, 40"
        ]
    );
    world.assert_no_errors();
}

#[test]
fn the_host_reads_back_the_mouse_behaviour_and_the_icon() {
    let world = World::new();
    // No script has asked for the service yet.
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::Default);
    assert!(world.runtime.mouse_icon_enabled());
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        print(UIS.MouseBehavior, UIS.MouseIconEnabled)
        UIS.MouseBehavior = Enum.MouseBehavior.LockCenter
        UIS.MouseIconEnabled = false
    "#,
    );
    assert_eq!(world.lines(), ["Enum.MouseBehavior.Default true"]);
    assert_eq!(world.runtime.mouse_behavior(), MouseBehavior::LockCenter);
    assert!(!world.runtime.mouse_icon_enabled());
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        UIS.MouseBehavior = "LockCurrentPosition"
        UIS.MouseIconEnabled = true
    "#,
    );
    assert_eq!(
        world.runtime.mouse_behavior(),
        MouseBehavior::LockCurrentPosition
    );
    assert!(world.runtime.mouse_icon_enabled());
    world.assert_no_errors();
}

#[test]
fn an_input_object_is_an_instance_that_lasts_from_press_to_release() {
    let world = World::new();
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        local first
        UIS.InputBegan:Connect(function(input)
            first = input
            print(typeof(input), input.ClassName, input:IsA("InputObject"), input.Parent)
            local held = UIS:GetKeysPressed()
            print(#held, held[1] == input, #UIS:GetMouseButtonsPressed())
            input:GetPropertyChangedSignal("UserInputState"):Connect(function()
                print("state", input.UserInputState.Name)
            end)
        end)
        UIS.InputEnded:Connect(function(input)
            print("same", input == first, input.KeyCode == Enum.KeyCode.W)
        end)
    "#,
    );
    frame(&world, &[InputEvent::KeyDown(Key::W)]);
    frame(&world, &[InputEvent::KeyUp(Key::W)]);
    assert_eq!(
        world.lines(),
        [
            "Instance InputObject true nil",
            "1 true 0",
            "state End",
            "same true true",
        ]
    );
    world.assert_no_errors();
}

#[test]
fn a_mouse_input_has_the_unknown_key_code() {
    let world = World::new();
    world.run(
        r#"
        game:GetService("UserInputService").InputBegan:Connect(function(input)
            print(input.KeyCode == Enum.KeyCode.Unknown, input.KeyCode)
        end)
    "#,
    );
    frame(&world, &[InputEvent::MouseButtonDown(MouseButton::Middle)]);
    assert_eq!(world.lines(), ["true Enum.KeyCode.None"]);
}

#[test]
fn the_space_key_asks_for_a_jump() {
    let world = World::new();
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        UIS.JumpRequest:Connect(function(...) print("jump", select('#', ...)) end)
    "#,
    );
    frame(&world, &[InputEvent::KeyDown(Key::W)]);
    frame(&world, &[InputEvent::KeyDown(Key::Space)]);
    frame(&world, &[InputEvent::KeyUp(Key::Space)]);
    assert_eq!(world.lines(), ["jump 0"]);
}

#[test]
fn a_frame_delivers_input_then_bound_functions_then_the_render_signals() {
    for world in [World::new(), World::immediate()] {
        world.run(
            r#"
            local RunService = game:GetService("RunService")
            local UIS = game:GetService("UserInputService")
            RunService.RenderStepped:Connect(function(dt) print("RenderStepped", dt) end)
            RunService.PreRender:Connect(function(dt) print("PreRender", dt) end)
            RunService.Heartbeat:Connect(function() print("Heartbeat") end)
            RunService:BindToRenderStep("camera", Enum.RenderPriority.Camera.Value, function(dt)
                print("camera", dt, UIS:IsKeyDown(Enum.KeyCode.W))
            end)
            RunService:BindToRenderStep("input", Enum.RenderPriority.Input.Value, function()
                print("input")
            end)
            RunService:BindToRenderStep("first", 0, function() print("first") end)
            UIS.InputBegan:Connect(function(input) print("began", input.KeyCode.Name) end)
        "#,
        );
        world.runtime.push_input(InputEvent::KeyDown(Key::W));
        world.runtime.render_step(0.25);
        assert_eq!(
            world.lines(),
            [
                "began W",
                "first",
                "input",
                "camera 0.25 true",
                "PreRender 0.25",
                "RenderStepped 0.25",
            ]
        );
        // The frame's part is not a step: time stands still and no step signal fires.
        assert_eq!(world.runtime.time(), 0.0);
        assert_eq!(world.runtime.step_count(), 0);
        world.clear();
        world.steps(1);
        assert_eq!(world.lines(), ["Heartbeat"]);
        world.assert_no_errors();
    }
}

#[test]
fn a_function_is_unbound_by_name_and_a_name_binds_one_function() {
    let world = World::new();
    world.run(
        r#"
        local RunService = game:GetService("RunService")
        RunService:BindToRenderStep("a", 1, function() print("old a") end)
        RunService:BindToRenderStep("a", 3, function() print("a") end)
        RunService:BindToRenderStep("b", 2, function()
            print("b")
            RunService:UnbindFromRenderStep("a")
        end)
        RunService:BindToRenderStep("c", 2, function() print("c") end)
        RunService:UnbindFromRenderStep("nothing bound")
    "#,
    );
    world.runtime.render_step(STEP);
    world.run(r#"game:GetService("RunService"):UnbindFromRenderStep("b")"#);
    world.runtime.render_step(STEP);
    assert_eq!(world.lines(), ["b", "c", "c"]);
    world.assert_no_errors();
}

#[test]
fn an_error_in_a_bound_function_is_reported_and_the_frame_goes_on() {
    let world = World::new();
    world.run(
        r#"
        local RunService = game:GetService("RunService")
        RunService:BindToRenderStep("bad", 1, function() error("oops") end)
        RunService:BindToRenderStep("good", 2, function() print("good") end)
    "#,
    );
    world.runtime.render_step(STEP);
    world.runtime.render_step(STEP);
    assert_eq!(
        world.of(placewright_script::OutputLevel::Print),
        ["good", "good"]
    );
    let errors = world.errors();
    assert_eq!(errors.len(), 2);
    assert!(errors[0].starts_with("test:3: oops"), "{}", errors[0]);
}

#[test]
fn the_methods_and_signals_belong_to_their_services_only() {
    let world = World::new();
    world.run(
        r#"
        local UIS = game:GetService("UserInputService")
        local RunService = game:GetService("RunService")
        print(pcall(function() return workspace.IsKeyDown end))
        print(pcall(function() return RunService.InputBegan end))
        print(pcall(function() return UIS.RenderStepped end))
        print(pcall(function() return UIS.BindToRenderStep end))
        print(pcall(function() return UIS.IsKeyDown(workspace, Enum.KeyCode.W) end))
        print(pcall(function() return UIS:IsKeyDown() end))
        print(UIS:IsKeyDown("W"), UIS:IsKeyDown(119), UIS:IsMouseButtonPressed(Enum.UserInputType.Keyboard))
        print(pcall(function()
            RunService:BindToRenderStep("x", Enum.RenderPriority.Camera, function() end)
        end))
        print(tostring(UIS.InputBegan), typeof(UIS.InputBegan))
    "#,
    );
    assert_eq!(
        world.lines(),
        [
            "false test:4: IsKeyDown is not a valid member of Workspace \"Workspace\"",
            "false test:5: InputBegan is not a valid member of RunService \"RunService\"",
            "false test:6: RenderStepped is not a valid member of UserInputService \"UserInputService\"",
            "false test:7: BindToRenderStep is not a valid member of UserInputService \"UserInputService\"",
            "false test:8: Expected ':' not '.' calling member function IsKeyDown",
            "false test:9: Argument 1 missing or nil",
            "false false false",
            "false test:12: Unable to cast RenderPriority to int",
            "Signal InputBegan RBXScriptSignal",
        ]
    );
}

#[test]
fn a_thread_can_wait_for_input() {
    let world = World::new();
    world.run(
        r#"
        local input = game:GetService("UserInputService").InputBegan:Wait()
        print("got", input.KeyCode.Name)
    "#,
    );
    frame(&world, &[InputEvent::KeyDown(Key::A)]);
    assert_eq!(world.lines(), ["got A"]);
}

#[test]
fn a_tree_without_the_input_classes_takes_events_and_says_nothing() {
    use placewright_core::{ClassDb, ClassTags, DataModel};
    use std::cell::RefCell;
    use std::rc::Rc;

    let mut classes = ClassDb::builder();
    classes
        .add_class("Instance", None, ClassTags::default())
        .add_class("DataModel", Some("Instance"), ClassTags::default());
    let model = Rc::new(RefCell::new(DataModel::new(Rc::new(classes.build()))));
    let runtime =
        placewright_script::Runtime::new(model, |_: placewright_script::OutputLevel, _: &str| {})
            .expect("the runtime starts");
    runtime.push_input(InputEvent::KeyDown(Key::W));
    runtime.push_input(InputEvent::FocusLost);
    runtime.render_step(STEP);
    runtime.set_viewport_size([800.0, 600.0]);
    assert_eq!(runtime.camera(), None);
    assert_eq!(runtime.mouse_behavior(), MouseBehavior::Default);
}

#[test]
fn the_hosts_menu_releases_what_is_held_and_tells_scripts_deferred_and_immediate() {
    the_hosts_menu_releases_what_is_held_and_tells_scripts(World::real_with("Deferred"));
    the_hosts_menu_releases_what_is_held_and_tells_scripts(World::real_with("Immediate"));
}

#[test]
fn the_top_bar_begins_after_the_buttons_of_the_host() {
    the_top_bar_begins_after_the_hosts_buttons(World::real());
}
