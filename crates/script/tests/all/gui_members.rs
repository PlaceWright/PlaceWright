//! What GUI objects tell scripts of clicks and drags, what scripts settle of a drag, of
//! the order of a layout and of the points of a path, and the pad's other uses.

use crate::support::World;
use placewright_core::input::{PadButton, PadKind, Stick};
use placewright_script::{InputEvent, Key, MouseButton};

fn to(x: f32, y: f32) -> InputEvent {
    InputEvent::MouseMove {
        position: [x, y],
        delta: [0.0; 2],
    }
}

const DOWN: InputEvent = InputEvent::MouseButtonDown(MouseButton::Left);
const UP: InputEvent = InputEvent::MouseButtonUp(MouseButton::Left);

fn press(button: PadButton) -> [InputEvent; 2] {
    [1.0, 0.0].map(|value| InputEvent::PadButton {
        pad: 0,
        button,
        value,
    })
}

fn stick(x: f32, y: f32) -> InputEvent {
    InputEvent::PadStick {
        pad: 0,
        stick: Stick::Left,
        position: [x, y],
    }
}

fn pad(world: &World) {
    world.frame(&[InputEvent::PadConnected {
        pad: 0,
        kind: PadKind::Xbox,
        rumble: true,
    }]);
}

/// A player with a screen whose room begins at the top of the window, and in it an
/// object of 100 by 100 pixels at 100, 100, both as globals.
fn world(class: &str) -> World {
    let world = World::played();
    world.printed(&format!(
        r#"
        local screen = Instance.new("ScreenGui")
        screen.IgnoreGuiInset = true
        local object = Instance.new("{class}")
        object.Size = UDim2.fromOffset(100, 100)
        object.Position = UDim2.fromOffset(100, 100)
        object.Parent = screen
        screen.Parent = game:GetService("Players").LocalPlayer.PlayerGui
        _G.screen, _G.object = screen, object
        "#
    ));
    world
}

#[test]
fn a_button_tells_how_often_it_was_clicked_and_of_its_second_use() {
    let world = world("TextButton");
    world.run(
        r#"
        _G.object.Activated:Connect(function(input, count)
            print("activated", input.UserInputType.Name, count)
        end)
        _G.object.SecondaryActivated:Connect(function(input, ...)
            print("second", input.ClassName, input.UserInputType.Name, select('#', ...))
        end)
        "#,
    );
    world.frame(&[to(150.0, 150.0), DOWN, UP, DOWN, UP]);
    world.frame(&[
        InputEvent::MouseButtonDown(MouseButton::Right),
        InputEvent::MouseButtonUp(MouseButton::Right),
    ]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "activated MouseButton1 0",
            "activated MouseButton1 1",
            "second InputObject MouseButton2 0",
        ]
    );
    assert_eq!(
        world.printed("print(_G.object.GuiState)"),
        ["Enum.GuiState.Hover"]
    );
}

#[test]
fn enter_with_alt_and_the_right_stick_are_a_second_use_too() {
    let world = world("TextButton");
    world.run(
        r#"
        _G.object.Activated:Connect(function() print("first") end)
        _G.object.SecondaryActivated:Connect(function(input) print("second", input.KeyCode.Name) end)
        game:GetService("GuiService").SelectedObject = _G.object
        "#,
    );
    pad(&world);
    world.frame(&press(PadButton::R3));
    world.frame(&[
        InputEvent::KeyDown(Key::LeftAlt),
        InputEvent::KeyDown(Key::Return),
        InputEvent::KeyUp(Key::Return),
        InputEvent::KeyUp(Key::LeftAlt),
    ]);
    world.assert_no_errors();
    assert_eq!(world.lines(), ["second ButtonR3", "second Return"]);
}

#[test]
fn the_older_dragging_tells_where_it_began_and_where_it_ended() {
    let world = world("Frame");
    world.run(
        r#"
        _G.object.Active = true
        _G.object.Draggable = true
        _G.object.DragBegin:Connect(function(from) print("begin", from) end)
        _G.object.DragStopped:Connect(function(x, y) print("stopped", x, y) end)
        "#,
    );
    world.frame(&[to(150.0, 150.0), DOWN]);
    world.frame(&[to(170.0, 160.0)]);
    world.frame(&[UP]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        ["begin {0, 100}, {0, 100}", "stopped 170 102"]
    );
    assert_eq!(
        world.printed("print(_G.object.Position)"),
        ["{0, 120}, {0, 110}"]
    );
}

#[test]
fn a_detector_tells_of_a_drag_and_its_constraints_have_their_say_in_order() {
    let world = world("Frame");
    world.run(
        r#"
        local detector = Instance.new("UIDragDetector")
        detector.Parent = _G.object
        _G.detector = detector
        for _, name in { "DragStart", "DragContinue", "DragEnd" } do
            detector[name]:Connect(function(at, ...)
                print(name, typeof(at), at, select('#', ...))
            end)
        end
        detector:AddConstraintFunction(5, function(position, rotation)
            print("five", position, rotation)
            return position + UDim2.fromOffset(0, 10), rotation
        end)
        _G.one = detector:AddConstraintFunction(1, function(position, rotation)
            print("one", position)
            return position
        end)
        detector:AddConstraintFunction(1, function() print("one, later") end)
        print(typeof(_G.one), _G.one.Connected)
        "#,
    );
    world.frame(&[to(150.0, 150.0), DOWN]);
    world.frame(&[to(170.0, 160.0)]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "RBXScriptConnection true",
            "DragStart Vector2 150, 92 0",
            "one, later",
            "one {0, 120}, {0, 110}",
            "five {0, 120}, {0, 110} 0",
            "DragContinue Vector2 170, 102 0",
        ]
    );
    assert_eq!(
        world.printed("print(_G.object.Position) _G.one:Disconnect() print(_G.one.Connected)"),
        ["{0, 120}, {0, 120}", "false"]
    );
    world.clear();
    // The next motion counts from where the drag began, not from what was made of it.
    world.frame(&[to(180.0, 160.0), UP]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "one, later",
            "five {0, 130}, {0, 110} 0",
            "DragContinue Vector2 180, 102 0",
            "DragEnd Vector2 180, 102 0",
        ]
    );
}

#[test]
fn a_scriptable_detector_goes_where_its_function_says() {
    let world = world("Frame");
    world.run(
        r#"
        local detector = Instance.new("UIDragDetector")
        detector.DragStyle = Enum.UIDragDetectorDragStyle.Scriptable
        detector.Parent = _G.object
        _G.detector = detector
        detector:SetDragStyleFunction(function(at)
            if at.X > 300 then return nil end
            return UDim2.fromOffset(at.X, 40), 30
        end)
        print(detector:GetReferencePosition(), detector:GetReferenceRotation())
        "#,
    );
    world.frame(&[to(150.0, 150.0), DOWN]);
    world.frame(&[to(200.0, 160.0)]);
    world.frame(&[to(400.0, 160.0)]);
    world.assert_no_errors();
    assert_eq!(world.lines(), ["{0, 100}, {0, 42} 0"]);
    assert_eq!(
        world.printed("print(_G.object.Position, _G.object.Rotation)"),
        ["{0, 200}, {0, 40} 30"]
    );
    // How far it goes from where it is, as the function says that is what it gives.
    world.printed(
        r#"_G.detector:SetDragStyleFunction(function()
            return UDim2.fromOffset(5, 0), 0, Enum.UIDragDetectorDragRelativity.Relative
        end)"#,
    );
    world.frame(&[to(401.0, 160.0)]);
    assert_eq!(
        world.printed("print(_G.object.Position)"),
        ["{0, 205}, {0, 40}"]
    );
    world.refuses(&[
        (
            "_G.detector:SetDragStyleFunction(nil)",
            "Argument 1 missing or nil",
        ),
        (
            "_G.detector:AddConstraintFunction(1)",
            "Argument 2 missing or nil",
        ),
        (
            "_G.detector:AddConstraintFunction(1, 2)",
            "Unable to cast double to Function",
        ),
    ]);
}

#[test]
fn the_stick_drags_what_is_selected_and_lets_go_of_it_at_rest() {
    let world = world("TextButton");
    world.run(
        r#"
        local detector = Instance.new("UIDragDetector")
        detector.Parent = _G.object
        for _, name in { "DragStart", "DragEnd" } do
            detector[name]:Connect(function() print(name) end)
        end
        local other = _G.object:Clone()
        other:ClearAllChildren()
        other.Position = UDim2.fromOffset(400, 100)
        other.Parent = _G.screen
        game:GetService("GuiService").SelectedObject = _G.object
        "#,
    );
    pad(&world);
    world.frame(&[stick(1.0, 0.0)]);
    for _ in 0..10 {
        world.frame(&[]);
    }
    world.frame(&[stick(0.0, 0.0)]);
    world.frame(&[]);
    world.assert_no_errors();
    assert_eq!(world.lines(), ["DragStart", "DragEnd"]);
    let after = world.printed(
        r#"
        print(game:GetService("GuiService").SelectedObject == _G.object)
        print(_G.object.Position.X.Offset > 110, _G.object.Position.Y.Offset)
        "#,
    );
    assert_eq!(after, ["true", "true 100"]);
}

#[test]
fn the_bumpers_turn_the_pages_of_what_is_selected() {
    let world = world("Frame");
    world.run(
        r#"
        local pages = Instance.new("UIPageLayout")
        pages.Animated = false
        pages.SortOrder = Enum.SortOrder.LayoutOrder
        pages.Parent = _G.object
        for i = 1, 2 do
            local button = Instance.new("TextButton")
            button.Name = "Page" .. i
            button.LayoutOrder = i
            button.Size = UDim2.fromScale(1, 1)
            button.Parent = _G.object
        end
        _G.pages = pages
        "#,
    );
    world.frame(&[]);
    world.printed(r#"game:GetService("GuiService").SelectedObject = _G.object.Page1"#);
    pad(&world);
    world.frame(&press(PadButton::R1));
    let shown = r#"print(_G.pages.CurrentPage, game:GetService("GuiService").SelectedObject)"#;
    assert_eq!(world.printed(shown), ["Page2 Page2"]);
    world.frame(&press(PadButton::L1));
    assert_eq!(world.printed(shown), ["Page1 Page1"]);
    world.assert_no_errors();
}

#[test]
fn a_button_plays_its_haptic_effects() {
    let world = world("TextButton");
    pad(&world);
    world.run(
        r#"
        local effect = Instance.new("HapticEffect")
        effect.Type = Enum.HapticEffectType.GameplayCollision
        effect.Parent = _G.object
        _G.object.PressHapticEffect = effect
        effect.Ended:Connect(function() print("ended") end)
        "#,
    );
    world.frame(&[to(150.0, 150.0), DOWN]);
    assert!(world.runtime.take_rumble()[0].motors[0] > 0.0);
    for _ in 0..60 {
        world.frame(&[]);
    }
    world.assert_no_errors();
    assert_eq!(world.lines(), ["ended"]);
    assert_eq!(world.runtime.take_rumble()[0].motors[0], 0.0);
}

#[test]
fn a_script_puts_the_objects_of_a_layout_in_order() {
    let world = world("Frame");
    world.run(
        r#"
        local list = Instance.new("UIListLayout")
        list.SortOrder = Enum.SortOrder.Custom
        list.Parent = _G.object
        _G.add = function(name, order)
            local frame = Instance.new("Frame")
            frame.Name = name
            frame.LayoutOrder = order
            frame.Size = UDim2.fromOffset(10, 10)
            frame.Parent = _G.object
        end
        for i = 1, 3 do _G.add("N" .. i, i) end
        _G.calls = 0
        list:SetCustomSortFunction(function(a, b)
            _G.calls += 1
            return a.LayoutOrder > b.LayoutOrder
        end)
        _G.list = list
        _G.show = function()
            local all = _G.object:GetChildren()
            table.remove(all, 1)
            table.sort(all, function(a, b) return a.AbsolutePosition.Y < b.AbsolutePosition.Y end)
            local names = {}
            for _, one in all do table.insert(names, one.Name) end
            print(table.concat(names, " "))
        end
        "#,
    );
    world.frame(&[]);
    assert_eq!(world.printed("_G.show()"), ["N3 N2 N1"]);
    // Another `LayoutOrder` is nothing of the layout's, but another object is.
    world.printed("_G.object.N1.LayoutOrder = 9 _G.calls = 0");
    world.frame(&[]);
    assert_eq!(
        world.printed("print(_G.calls) _G.show()"),
        ["0", "N3 N2 N1"]
    );
    world.printed("_G.add('N4', 5)");
    world.frame(&[]);
    assert_eq!(world.printed("_G.show()"), ["N1 N4 N3 N2"]);
    world.printed("_G.object.N2.LayoutOrder = 100 _G.list:ApplyLayout()");
    assert_eq!(world.printed("_G.show()"), ["N2 N1 N4 N3"]);
    world.assert_no_errors();
    world.refuses(&[(
        "_G.list:SetCustomSortFunction(4)",
        "Unable to cast double to Function",
    )]);
}

#[test]
fn a_layer_says_what_of_it_is_under_a_point_and_a_canvas_how_fast_it_goes() {
    let world = world("ScrollingFrame");
    let lines = world.printed(
        r#"
        local other = Instance.new("ScreenGui")
        other.Parent = _G.screen.Parent
        print(#_G.screen:GetGuiObjectsAtPosition(150, 92), #other:GetGuiObjectsAtPosition(150, 92))
        print(_G.object:GetScrollVelocity())
        _G.object:ResetScrollVelocity()
        "#,
    );
    assert_eq!(lines, ["1 0", "0, 0"]);
}

#[test]
fn a_path_is_made_of_points_and_measured_in_what_it_is_in() {
    let world = world("Frame");
    let lines = world.printed(
        r#"
        _G.object.Size = UDim2.fromOffset(400, 400)
        local path = Instance.new("Path2D")
        path.Thickness = 1
        path.ControlPointChanged:Connect(function(...) _G.told = (_G.told or 0) + 1 end)
        local at = function(x, y) return Path2DControlPoint.new(UDim2.fromOffset(x, y)) end
        path:SetControlPoints({ at(0, 0), at(100, 0) })
        path.Parent = _G.object
        _G.path = path
        path:InsertControlPoint(3, at(100, 9))
        path:UpdateControlPoint(3, at(100, 300))
        path:InsertControlPoint(1, at(7, 7))
        path:RemoveControlPoint(1)
        print(path:GetMaxControlPoints(), #path:GetControlPoints(), path:GetControlPoint(3).Position)
        print(path:GetLength(), path:GetBoundingRect())
        print(path:GetPositionOnCurve(0.25), math.round(path:GetTangentOnCurve(0.25).X))
        print(math.abs(path:GetPositionOnCurveArcLength(0.5).Y.Scale - 0.25) < 1e-3, path:GetTangentOnCurveArcLength(0.5).X)
        print(#path:Clone():GetControlPoints())
        "#,
    );
    assert_eq!(
        lines,
        [
            "100 3 {0, 100}, {0, 300}",
            "400 -1, -1, 101, 301",
            "{0.125, 0}, {0, 0} 100",
            "true 0",
            "3",
        ]
    );
    assert_eq!(world.printed("print(_G.told)"), ["5"]);
    world.refuses(&[
        (
            "_G.path:GetControlPoint(4)",
            "Path2D:GetControlPoint() at index 4 access out of bounds",
        ),
        (
            "_G.path:SetControlPoints(4)",
            "Unable to cast double to Array",
        ),
        ("_G.path:SetControlPoints({ 4 })", "Variant cast failed"),
        (
            "_G.path:UpdateControlPoint(1, 4)",
            "Unable to cast double to Path2DControlPoint",
        ),
        (
            "_G.path:SetControlPoints({}) _G.path:GetPositionOnCurve(0)",
            "Path2D:GetPositionOnCurve() attempting to query with zero segments",
        ),
    ]);
    world.printed("_G.path.Parent = nil");
    world.refuses(&[(
        "_G.path:GetLength()",
        "Attempting to use Path2D with invalid parent",
    )]);
}

#[test]
fn the_screen_is_held_as_the_place_says_until_a_script_says_otherwise() {
    let world = World::played();
    world.run(
        r#"
        local gui = game:GetService("Players").LocalPlayer.PlayerGui
        game:GetService("StarterGui").ScreenOrientation = Enum.ScreenOrientation.Sensor
        print(gui.ScreenOrientation.Name, gui.CurrentScreenOrientation.Name)
        gui:GetPropertyChangedSignal("CurrentScreenOrientation"):Connect(function()
            print("turned", gui.CurrentScreenOrientation.Name)
        end)
        "#,
    );
    world.frame(&[]);
    assert_eq!(world.runtime.screen_orientation(), 4);
    world.runtime.set_viewport_size([400.0, 800.0]);
    world.frame(&[]);
    world.run(
        r#"
        local gui = game:GetService("Players").LocalPlayer.PlayerGui
        gui.ScreenOrientation = Enum.ScreenOrientation.Portrait
        print(gui.ScreenOrientation.Name, game:GetService("StarterGui").ScreenOrientation.Name)
        print(pcall(function() gui.CurrentScreenOrientation = Enum.ScreenOrientation.Portrait end))
        "#,
    );
    assert_eq!(world.runtime.screen_orientation(), 3);
    assert_eq!(
        world.lines(),
        [
            "Sensor LandscapeLeft",
            "turned Portrait",
            "Portrait Sensor",
            "false test:5: Unable to assign property CurrentScreenOrientation. Property is read only",
        ]
    );
}

#[test]
fn what_roblox_keeps_from_scripts_says_so() {
    let world = World::played();
    world.run(
        r#"
        local gui = game:GetService("StarterGui")
        print(gui.ShowDevelopmentGui)
        print(pcall(function() return gui.VirtualCursorMode end))
        print(pcall(function() gui.VirtualCursorMode = Enum.VirtualCursorMode.Enabled end))
        print(pcall(function() return gui.ProcessUserInput end))
        print(pcall(function() return Instance.new("ViewportFrame").IsMirrored end))
        local model = Instance.new("WorldModel")
        print(pcall(model.StepPhysics, model, 0.1))
        print(pcall(model.IKMoveTo, model, Instance.new("Part"), CFrame.identity))
        "#,
    );
    assert_eq!(
        world.lines(),
        [
            "true",
            "false test:4: The current thread cannot read 'VirtualCursorMode' (lacking capability PluginOrOpenCloud)",
            "false test:5: The current thread cannot write 'VirtualCursorMode' (lacking capability PluginOrOpenCloud)",
            "false test:6: The current thread cannot read 'ProcessUserInput' (lacking capability Plugin)",
            "false test:7: The current thread cannot read 'IsMirrored' (lacking capability RobloxScript)",
            "false The current thread cannot call 'StepPhysics' (lacking capability Plugin)",
            "false The current thread cannot call 'IKMoveTo' (lacking capability Plugin)",
        ]
    );
}

#[test]
fn no_ad_is_ever_served_and_each_shows_its_own_picture() {
    let world = World::played();
    world.run(
        r#"
        local ad = Instance.new("AdGui")
        print(ad.AdShape.Name, ad.EnableVideoAds, ad.Status.Name, ad.FallbackImage == "")
        ad.OnAdEvent = function() return true end
        print(pcall(function() return ad.OnAdEvent end))
        "#,
    );
    assert_eq!(
        world.lines(),
        [
            "HorizontalRectangle true Inactive true",
            "false test:5: OnAdEvent is a callback member of AdGui; you can only set the callback value, get is not available",
        ]
    );
    world.run(
        r#"
        local part = Instance.new("Part", workspace)
        local ad = Instance.new("AdGui")
        ad.Face = Enum.NormalId.Left
        ad.Parent = part
        _G.ad = ad
        "#,
    );
    // What shows it is the engine's own, out of scripts' sight.
    let shown = || {
        let model = world.model.borrow();
        let core = model.service("CoreGui")?;
        let screen = model.find_first_child(core, "AdGui").unwrap()?;
        let label = model
            .find_first_child_of_class(screen, "ImageLabel")
            .unwrap()?;
        let on = model.read(screen).instance("Adornee")?;
        Some((
            model.read(screen).flag("Enabled", false),
            model.class_name(on).unwrap().to_string(),
            model.read(screen).item("Face", 9),
            model.get(label, "Image").unwrap(),
        ))
    };
    world.frame(&[]);
    assert_eq!(shown(), None);
    world.run(r#"_G.ad.FallbackImage = "rbxassetid://5""#);
    world.frame(&[]);
    let picture = placewright_core::Value::string("rbxassetid://5");
    let ours = Some((true, "Part".to_owned(), 3, picture));
    assert_eq!(shown(), ours);
    world.run("_G.ad.Enabled = false");
    world.frame(&[]);
    assert!(!shown().unwrap().0);
    world.run("_G.ad:Destroy()");
    world.frame(&[]);
    assert_eq!(shown(), None);
    world.assert_no_errors();
}

fn pad_button(button: PadButton, value: f32) -> InputEvent {
    InputEvent::PadButton {
        pad: 0,
        button,
        value,
    }
}

#[test]
fn a_gamepad_moves_a_pointer_of_its_own_and_presses_with_it() {
    let world = world("TextButton");
    pad(&world);
    world.run(
        r#"
        local service = game:GetService("GamepadService")
        print(service.GamepadCursorEnabled)
        service:GetPropertyChangedSignal("GamepadCursorEnabled"):Connect(function()
            print("cursor", service.GamepadCursorEnabled)
        end)
        _G.object.MouseEnter:Connect(function() print("over") end)
        _G.object.MouseLeave:Connect(function() print("off") end)
        _G.object.Activated:Connect(function(input) print("pressed", input.KeyCode.Name) end)
        service:EnableGamepadCursor(_G.object)
        print(game:GetService("UserInputService"):GetMouseLocation())
        "#,
    );
    world.frame(&press(PadButton::A));
    // Half a second with the stick to the right takes it off the button.
    world.frame(&[stick(1.0, 0.0)]);
    for _ in 0..30 {
        world.frame(&[]);
    }
    world.frame(&press(PadButton::A));
    // The mouse takes the pointer back.
    world.frame(&[to(10.0, 10.0)]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "false",
            "150, 150",
            "over",
            "cursor true",
            "pressed ButtonA",
            "off",
            "cursor false",
        ]
    );
}

#[test]
fn the_cursor_begins_in_the_middle_where_it_cannot_begin_on_the_object() {
    let world = world("Frame");
    world.runtime.set_viewport_size([800.0, 600.0]);
    world.run(
        r#"
        local service = game:GetService("GamepadService")
        local where = function() return game:GetService("UserInputService"):GetMouseLocation() end
        service:EnableGamepadCursor()
        print(where())
        service:EnableGamepadCursor(_G.object)
        print(where())
        _G.object.Visible = false
        service:EnableGamepadCursor(_G.object)
        print(where())
        service:DisableGamepadCursor()
        print(service.GamepadCursorEnabled)
        print(pcall(service.EnableGamepadCursor, service, workspace))
        print(pcall(service.EnableGamepadCursor, service, Instance.new("Frame")))
        "#,
    );
    assert_eq!(
        world.lines(),
        [
            "400, 300",
            "150, 150",
            "The gamepad cursor begins in the middle of the screen and not on the object: it is not visible",
            "400, 300",
            "false",
            "false GamepadService:EnableGamepadCursor needs a GuiObject",
            "false GamepadService:EnableGamepadCursor needs a GuiObject in the PlayerGui",
        ]
    );
}

#[test]
fn a_place_that_gives_the_cursor_has_the_select_button_show_it() {
    let world = world("TextButton");
    pad(&world);
    {
        let gui = world.service("StarterGui");
        let mut model = world.model.borrow_mut();
        let enabled = placewright_core::Value::enum_item("VirtualCursorMode", 2);
        model.set(gui, "VirtualCursorMode", enabled).unwrap();
    }
    let ask = r#"print(game:GetService("GamepadService").GamepadCursorEnabled,
        game:GetService("GuiService").SelectedObject)"#;
    world.frame(&[pad_button(PadButton::Select, 1.0)]);
    world.frame(&[pad_button(PadButton::Select, 0.0)]);
    world.run(ask);
    world.frame(&[pad_button(PadButton::Select, 1.0)]);
    world.run(ask);
    assert_eq!(world.lines(), ["true nil", "false nil"]);
}

/// What a script hears as scaled text and wrapped text change together, as in Studio: at
/// once, a listener of the first change finds the other as it was.
#[test]
fn scaled_and_wrapped_text_change_together() {
    const WATCH: &str = r#"
        local label = Instance.new("TextLabel")
        local function is() return `{label.TextScaled} {label.TextWrapped}` end
        label.Changed:Connect(function(name) print(name, is()) end)
        label:GetPropertyChangedSignal("TextWrapped"):Connect(function() print("wrapped", is()) end)
    "#;
    let set = format!("{WATCH} label.TextScaled = true task.wait() label.TextWrapped = false");
    World::real_with("Immediate").prints_in(
        3,
        &set,
        &[
            "TextScaled true false",
            "TextWrapped true true",
            "wrapped true true",
            "TextWrapped true false",
            "wrapped true false",
            "TextScaled false false",
        ],
    );
    let deferred = World::real_with("Deferred");
    deferred.prints_in(
        3,
        &set,
        &[
            "TextScaled true true",
            "TextWrapped true true",
            "wrapped true true",
            "TextWrapped false false",
            "wrapped false false",
            "TextScaled false false",
        ],
    );
    // A listener that clears what is not yet set has no say; one that is gone pulls nothing.
    World::real_with("Immediate").prints(
        r#"
        local label = Instance.new("TextLabel")
        label:GetPropertyChangedSignal("TextScaled"):Connect(function() label.TextWrapped = false end)
        label.TextScaled = true
        print(label.TextScaled, label.TextWrapped)
        local gone = Instance.new("TextLabel")
        gone.Changed:Connect(function() gone:Destroy() end)
        gone.TextScaled = true
        print("went on")
        "#,
        &["true true", "went on"],
    );
}

#[test]
fn a_tween_of_scaled_text_wraps_it() {
    for (goal, is) in [
        ("TextScaled = true", "true true"),
        ("TextScaled = true, TextWrapped = false", "false false"),
    ] {
        let source = format!(
            r#"
            local label = Instance.new("TextLabel")
            local info = TweenInfo.new(0.05)
            game:GetService("TweenService"):Create(label, info, {{ {goal} }}):Play()
            task.wait(0.2)
            print(label.TextScaled, label.TextWrapped)
            "#
        );
        World::real_with("Immediate").prints_in(30, &source, &[is]);
    }
}
