//! `TweenService`, its tweens, and the older tween methods of a `GuiObject`.

mod support;

use placewright_core::Value;
use support::World;

/// A world with a `Frame` named `f`, the service as `ts`, and `play`, which makes a
/// linear tween and plays it.
const SETUP: &str = "
    local ts = game:GetService('TweenService')
    local f = Instance.new('Frame')
    f.Name = 'F' f.Parent = game:GetService('StarterGui')
    local function linear(time, ...)
        return TweenInfo.new(time, Enum.EasingStyle.Linear, Enum.EasingDirection.Out, ...)
    end
    local function state(t) return t.PlaybackState.Name end
    local function watch(t, name)
        t.Completed:Connect(function(s) print(name .. ' ' .. s.Name) end)
    end
";

fn world(source: &str) -> World {
    let world = World::real();
    world.run(&format!("{SETUP}{source}"));
    world.assert_no_errors();
    world
}

/// The frame's `property`.
fn frame(world: &World, property: &str) -> Value {
    let model = world.model.borrow();
    let gui = model.service("StarterGui").unwrap();
    let frame = model.find_first_child(gui, "F").unwrap().unwrap();
    model.get(frame, property).unwrap()
}

/// The frame's transparency, in hundredths.
#[track_caller]
fn faded(world: &World) -> i64 {
    match frame(world, "BackgroundTransparency") {
        Value::Number(n) => (n * 100.0).round() as i64,
        other => panic!("not a number: {other:?}"),
    }
}

#[test]
fn a_tween_moves_with_simulated_time_and_ends_on_its_goal() {
    let world = world(
        "local t = ts:Create(f, linear(1), { BackgroundTransparency = 1 })
        print(state(t), t.Instance == f, t.TweenInfo == linear(1), t.ClassName, t.Parent)
        watch(t, 't')
        t:Play() print(state(t))
        task.wait(0.5) print(state(t), f.BackgroundTransparency)",
    );
    assert_eq!(world.lines(), ["Begin true true Tween nil", "Playing"]);
    world.steps(15);
    assert_eq!(faded(&world), 25);
    world.steps(15);
    assert_eq!(world.lines()[2], "Playing 0.5");
    world.steps(29);
    assert_eq!(world.lines().len(), 3);
    world.steps(1);
    assert_eq!(world.lines()[3], "t Completed");
    assert_eq!(frame(&world, "BackgroundTransparency"), Value::Number(1.0));
    assert!(world.runtime.is_idle());
}

#[test]
fn a_wait_as_long_as_a_tween_ends_in_the_same_step() {
    for (time, delay) in [
        (0.1, 0.0),
        (0.7, 0.0),
        (1.3, 0.25),
        (0.0, 0.0),
        (1.0 / 60.0, 0.1),
    ] {
        let world = world(&format!(
            "task.wait(0.05)
            local t = ts:Create(f, linear({time}, 0, false, {delay}), {{ BackgroundTransparency = 1 }})
            t:Play()
            task.wait({time} + {delay})
            print(state(t), f.BackgroundTransparency)"
        ));
        world.steps(120);
        assert_eq!(world.lines(), ["Completed 1"], "{time} after {delay}");
    }
}

#[test]
fn change_signals_fire_as_it_moves() {
    let world = world(
        "local n = 0
        f:GetPropertyChangedSignal('BackgroundTransparency'):Connect(function() n += 1 end)
        ts:Create(f, linear(0.5), { BackgroundTransparency = 1 }):Play()
        task.wait(0.6) print(n)",
    );
    world.steps(40);
    assert_eq!(world.lines(), ["30"]);
}

#[test]
fn it_repeats_and_reverses() {
    let world = world(
        "local t = ts:Create(f, linear(0.5, 1, true), { BackgroundTransparency = 1 })
        watch(t, 't') t:Play()",
    );
    let mut seen = Vec::new();
    for _ in 0..4 {
        world.steps(15);
        seen.push(faded(&world));
        world.steps(15);
        seen.push(faded(&world));
    }
    assert_eq!(seen, [50, 100, 50, 0, 50, 100, 50, 0]);
    assert_eq!(world.lines(), ["t Completed"]);
}

#[test]
fn a_negative_repeat_count_never_ends() {
    let world = world(
        "local t = ts:Create(f, linear(0.5, -1), { BackgroundTransparency = 1 })
        watch(t, 't') t:Play()",
    );
    world.steps(60 * 20 + 15);
    assert_eq!(faded(&world), 50);
    assert_eq!(world.lines(), Vec::<String>::new());
    assert!(!world.runtime.is_idle());
}

#[test]
fn a_delay_comes_once_and_the_start_is_read_after_it() {
    let world = world(
        "local t = ts:Create(f, linear(0.5, 0, false, 0.5), { BackgroundTransparency = 1 })
        t:Play() print(state(t))
        t:Pause() print(state(t))
        task.wait(0.25) f.BackgroundTransparency = 0.5",
    );
    world.steps(30);
    assert_eq!(world.lines(), ["Delayed", "Delayed"]);
    assert_eq!(faded(&world), 50);
    world.steps(15);
    assert_eq!(faded(&world), 75);
    world.steps(15);
    assert_eq!(faded(&world), 100);
}

#[test]
fn pause_keeps_the_place_and_cancel_loses_it() {
    let world = world(
        "local t = ts:Create(f, linear(1), { BackgroundTransparency = 1 })
        watch(t, 't')
        t:Pause() print(state(t))
        t:Play() task.wait(0.25)
        t:Pause() print(state(t), f.BackgroundTransparency)
        task.wait(1) print(f.BackgroundTransparency)
        t:Play() task.wait(0.25) print(f.BackgroundTransparency)
        t:Cancel() print(state(t), f.BackgroundTransparency)
        task.wait(1)
        t:Play() task.wait(0.5) print(f.BackgroundTransparency)
        task.wait(0.5) print(f.BackgroundTransparency)
        t:Cancel() print(state(t))",
    );
    world.steps(240);
    assert_eq!(
        world.lines(),
        [
            "Begin",
            "Paused 0.25",
            "0.25",
            "0.5",
            "Cancelled 0.5",
            "t Cancelled",
            "0.75",
            "1",
            "Completed",
            "t Completed",
        ]
    );
}

#[test]
fn a_newer_tween_takes_the_property_over() {
    let world = world(
        "local a = ts:Create(f, linear(1), { BackgroundTransparency = 1 })
        local b = ts:Create(f, linear(1), { Rotation = 90 })
        local c = ts:Create(f, linear(1), { BackgroundTransparency = 0 })
        watch(a, 'a') watch(b, 'b') watch(c, 'c')
        a:Play() b:Play()
        task.wait(0.5) c:Play() print(state(a), state(b), state(c))",
    );
    world.steps(30);
    world.steps(30);
    assert_eq!(faded(&world), 25);
    assert_eq!(
        world.lines(),
        ["Cancelled Playing Playing", "a Cancelled", "b Completed"]
    );
    world.steps(30);
    assert_eq!(world.lines()[3], "c Completed");
    assert_eq!(faded(&world), 0);
}

#[test]
fn playing_again_starts_from_where_the_properties_are() {
    let world = world(
        "local t = ts:Create(f, linear(0.5), { BackgroundTransparency = 1 })
        t:Play() t:Play() task.wait(0.5) print(state(t))
        f.BackgroundTransparency = 0.5
        t:Play() task.wait(0.25) print(f.BackgroundTransparency)",
    );
    world.steps(60);
    assert_eq!(world.lines(), ["Completed", "0.75"]);
}

#[test]
fn every_type_the_docs_list() {
    let world = world(
        "f.Size = UDim2.new()
        local part, image = Instance.new('Part'), Instance.new('ImageLabel')
        part.Color = Color3.new(0, 0, 0) part.Position = Vector3.zero image.SliceCenter = Rect.new()
        local corner = Instance.new('UICorner') corner.CornerRadius = UDim.new()
        local function half(object, name, goal)
            ts:Create(object, linear(1), { [name] = goal }):Play()
            task.delay(0.5, function() print(name, object[name]) end)
            task.delay(1, function() print(name, object[name]) end)
        end
        half(f, 'Size', UDim2.new(1, 10, 0.5, 20))
        half(f, 'Visible', false)
        half(f, 'AnchorPoint', Vector2.new(1, 0.5))
        half(f, 'ZIndex', 11)
        half(part, 'Color', Color3.new(1, 1, 0))
        half(part, 'Position', Vector3.new(2, 4, 6))
        half(part, 'Material', Enum.Material.Wood)
        half(image, 'SliceCenter', Rect.new(2, 2, 8, 8))
        half(corner, 'CornerRadius', UDim.new(1, 8))
        half(workspace.CurrentCamera or Instance.new('Camera', workspace), 'CFrame', CFrame.new(0, 0, 10))",
    );
    world.steps(60);
    let lines = world.lines();
    let expected = [
        ("Size", "{0.5, 5}, {0.25, 10}", "{1, 10}, {0.5, 20}"),
        ("Visible", "false", "false"),
        ("AnchorPoint", "0.5, 0.25", "1, 0.5"),
        ("ZIndex", "6", "11"),
        ("Color", "0.5, 0.5, 0", "1, 1, 0"),
        ("Position", "1, 2, 3", "2, 4, 6"),
        ("Material", "Enum.Material.Wood", "Enum.Material.Wood"),
        ("SliceCenter", "1, 1, 4, 4", "2, 2, 8, 8"),
        ("CornerRadius", "0.5, 4", "1, 8"),
    ];
    for (index, (name, half, whole)) in expected.iter().enumerate() {
        assert_eq!(lines[index], format!("{name} {half}"));
        assert_eq!(lines[index + 10], format!("{name} {whole}"));
    }
    assert!(lines[19].starts_with("CFrame 0, 0, 10, 1"), "{}", lines[19]);
}

#[test]
fn create_refuses_what_cannot_be_tweened() {
    let world = World::real();
    let make = |goals: &str| {
        format!(
            "game:GetService('TweenService'):Create(Instance.new('TextLabel'), TweenInfo.new(), {goals})"
        )
    };
    world.refuses(&[
        (
            &make("{ Nothing = 1 }"),
            "TweenService:Create no property named 'Nothing' for object 'TextLabel'",
        ),
        (
            &make("{ Rotation = Vector2.one }"),
            "TweenService:Create property named 'Rotation' cannot be tweened due to type mismatch (property is a 'number', but given type is 'Vector2')",
        ),
        (
            &make("{ Text = 'a' }"),
            "TweenService:Create property named 'Text' on object 'TextLabel' is not a data type that can be tweened",
        ),
        (
            &make("{ AbsoluteSize = Vector2.one }"),
            "TweenService:Create property named 'AbsoluteSize' on object 'TextLabel' is read only",
        ),
        (
            "game:GetService('TweenService'):Create(nil, TweenInfo.new(), {})",
            "Argument 1 missing or nil",
        ),
        (
            "game:GetService('TweenService'):Create(workspace, 3, {})",
            "invalid argument #3 to 'Create' (TweenInfo expected, got number)",
        ),
    ]);
}

#[test]
fn get_value_is_the_curve_itself() {
    let world = World::real();
    let printed = world.printed(
        "local ts = game:GetService('TweenService')
        local E, D = Enum.EasingStyle, Enum.EasingDirection
        print(ts:GetValue(0.5, E.Quad, D.In), ts:GetValue(0.5, E.Quad, D.Out), ts:GetValue(0.25, E.Linear, D.In))
        print(ts:GetValue(-1, E.Sine, D.In), ts:GetValue(2, E.Bounce, D.InOut))
        print((pcall(ts.GetValue, ts, 0.5, E.Bezier, D.In)), (pcall(TweenInfo.new, 1, E.Spring)))",
    );
    assert_eq!(printed, ["0.25 0.75 0.25", "0 1", "false false"]);
}

#[test]
fn a_tween_of_something_destroyed_stops() {
    let world = world(
        "local t = ts:Create(f, linear(1), { BackgroundTransparency = 1 })
        watch(t, 't') t:Play()
        local g = Instance.new('Frame')
        local u = ts:Create(g, linear(1), { BackgroundTransparency = 1 })
        watch(u, 'u') u:Play()
        task.wait(0.5) f:Destroy() u:Destroy()
        task.wait(0.1) print(state(t), g.BackgroundTransparency)",
    );
    world.steps(60);
    assert_eq!(world.lines(), ["t Cancelled", "Cancelled 0.5"]);
    assert!(world.runtime.is_idle());
}

#[test]
fn a_callback_may_play_the_next_tween() {
    let world = world(
        "local there = ts:Create(f, linear(0.25), { BackgroundTransparency = 1 })
        local back = ts:Create(f, linear(0.25), { BackgroundTransparency = 0 })
        there.Completed:Connect(function() back:Play() end)
        back.Completed:Connect(function() there:Play() end)
        there:Play()",
    );
    world.steps(15);
    assert_eq!(faded(&world), 100);
    world.steps(15);
    assert_eq!(faded(&world), 0);
    world.steps(15);
    assert_eq!(faded(&world), 100);
    world.assert_no_errors();
}

#[test]
fn completed_can_be_waited_for_in_both_modes() {
    let world = World::real();
    let workspace = world.service("Workspace");
    let immediate = Value::enum_item("SignalBehavior", 1);
    let mut model = world.model.borrow_mut();
    model.set(workspace, "SignalBehavior", immediate).unwrap();
    drop(model);
    world.run(&format!(
        "{SETUP}
        local t = ts:Create(f, linear(0.5), {{ BackgroundTransparency = 1 }})
        t:Play() print(t.Completed:Wait(), f.BackgroundTransparency)"
    ));
    world.steps(30);
    world.assert_no_errors();
    assert_eq!(world.lines(), ["Enum.PlaybackState.Completed 1"]);
}

#[test]
fn the_older_methods_of_a_gui_object() {
    let world = world(
        "local E, D = Enum.EasingStyle, Enum.EasingDirection
        local to = UDim2.fromOffset(100, 0)
        f.Position, f.Size = UDim2.new(), UDim2.new()
        print(f:TweenPosition(to, D.In, E.Linear, 0.5, false, function(s) print('first', s) end))
        print(f:TweenSize(to, D.In, E.Linear, 0.5))
        task.wait(0.25) print(f.Position)
        print(f:TweenSizeAndPosition(to, UDim2.new(), D.In, E.Linear, 0.5, true, function(s) print('second', s) end))
        task.wait(0.5) print(f.Size, f.Position)
        print(f:TweenPosition(to)) task.wait(1) print(f.Position)",
    );
    world.steps(120);
    assert_eq!(
        world.lines(),
        [
            "true",
            "false",
            "{0, 50}, {0, 0}",
            "true",
            "first Enum.TweenStatus.Canceled",
            "{0, 100}, {0, 0} {0, 0}, {0, 0}",
            "true",
            "second Enum.TweenStatus.Completed",
            "{0, 100}, {0, 0}",
        ]
    );
}

#[test]
fn tweens_nobody_holds_are_forgotten_and_the_rest_play() {
    let world = world(
        "local kept = ts:Create(f, linear(0.5), { BackgroundTransparency = 1 })
        for i = 1, 2000 do ts:Create(f, linear(1), { Rotation = i }) end
        ts:Create(f, linear(0.5), { Rotation = 40 }):Play()
        for i = 1, 2000 do ts:Create(f, linear(1), { Rotation = i }) end
        kept:Play()",
    );
    world.steps(30);
    assert_eq!(faded(&world), 100);
    assert_eq!(frame(&world, "Rotation"), Value::Number(40.0));
}

#[test]
fn smooth_damp_steps_every_kind_of_value() {
    let world = world(
        r#"
        local function near(a, b) assert(math.abs(a - b) < 1e-5, `{a} is not {b}`) end
        local at, speed = ts:SmoothDamp(0, 10, 0, 1, math.huge, 0.1)
        near(at, 0.17263412) near(speed, 3.27578878)
        at, speed = ts:SmoothDamp(Vector2.new(1, 2), Vector2.new(5, -3), Vector2.zero, 0.5, nil, 0.1)
        near(at.X, 1.24624634) near(speed.Y, -5.36250544)
        at, speed = ts:SmoothDamp(Vector3.new(1, 2, 3), Vector3.new(5, -3, 9), Vector3.new(1, 0, 0), 0.5, 3, 0.1)
        near(at.Z, 3.06314039) near(speed.X, 1.13552511)
        at, speed = ts:SmoothDamp(CFrame.identity, CFrame.new(5, -3, 9), CFrame.new(), 0.5, 0.5, 0.1)
        assert(typeof(at) == "CFrame" and typeof(speed) == "CFrame")
        -- Left out, the time is that of the step the script runs in.
        task.wait()
        local a, b = ts:SmoothDamp(0, 10, 0, 1)
        local c, d = ts:SmoothDamp(0, 10, 0, 1, nil, 1 / 60)
        near(a, c) near(b, d)
        local function why(...) return select(2, pcall(ts.SmoothDamp, ts, ...)) end
        print(why("a", "b", "c", 1))
        print(why(0, Vector2.zero, 0, 1))
        print(why(0, 1, 0))
        "#,
    );
    world.steps(2);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "Unsupported type (string) for argument #1 in TweenService.SmoothDamp. SmoothDamp supports number, Vector2, Vector3, and CFrame.",
            "Unable to cast Vector2 to float",
            "Argument 4 missing or nil",
        ]
    );
}
