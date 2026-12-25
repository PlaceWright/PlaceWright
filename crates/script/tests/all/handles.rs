//! Handles and handle adornments under the pointer: what they tell, and what the game is
//! told of it.

mod support;

use std::rc::Rc;

use placewright_core::adorn::{Grip, Handle, HandleDepth};
use placewright_core::input::TouchPhase;
use placewright_core::value::CFrame;
use placewright_core::world::{Filter, PartHit, PartWorld};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_script::{InputEvent, MouseButton};
use support::World;

/// The pixels a stud takes up ten studs before the camera, in a picture 600 high.
const STUD: f32 = 42.844;

/// A square two studs wide, facing the camera.
fn square(id: InstanceId, grip: Grip, [x, y, z]: [f32; 3], depth: HandleDepth) -> Handle {
    let corner = |a: f32, b: f32| [x + a, y + b, z];
    Handle {
        id,
        grip,
        at: CFrame::from_position([x, y, z]),
        triangles: vec![
            [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0)],
            [corner(-1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)],
        ],
        lines: Vec::new(),
        depth,
    }
}

/// The pointer so many studs right of and above the middle, as far as ten studs away.
fn at(x: f32, y: f32) -> InputEvent {
    InputEvent::MouseMove {
        position: [400.0 + x * STUD, 300.0 - y * STUD],
        delta: [1.0, 0.0],
    }
}

const DOWN: InputEvent = InputEvent::MouseButtonDown(MouseButton::Left);
const UP: InputEvent = InputEvent::MouseButtonUp(MouseButton::Left);

/// A player who looks along -Z from the origin, and adornments of these classes that say
/// what they are told.
fn world(classes: &[&str]) -> (World, Vec<InstanceId>) {
    let world = World::played();
    world.run(
        r#"
        workspace.CurrentCamera.CameraType = Enum.CameraType.Scriptable
        workspace.CurrentCamera.CFrame = CFrame.identity
        _G.gui = game:GetService("Players").LocalPlayer.PlayerGui
        function _G.add(class, name)
            local made = Instance.new(class)
            made.Name = name
            local all = { "MouseButton1Down", "MouseButton1Up", "MouseEnter", "MouseLeave" }
            if made:IsA("HandlesBase") then table.insert(all, "MouseDrag") end
            for _, signal in all do
                made[signal]:Connect(function(...)
                    local said = { name, signal }
                    for _, value in { ... } do
                        table.insert(said, if type(value) == "number" then string.format("%.2f", value) else value.Name)
                    end
                    print(table.concat(said, " "))
                end)
            end
            made.Parent = _G.gui
        end
        local UIS = game:GetService("UserInputService")
        UIS.InputBegan:Connect(function(input, processed) print("began", input.UserInputType.Name, processed) end)
        "#,
    );
    let gui = {
        let model = world.model.borrow();
        let id = model.instances_of("PlayerGui").next();
        id.unwrap()
    };
    let mut ids = Vec::new();
    for (n, class) in classes.iter().enumerate() {
        world.run(&format!("_G.add('{class}', 'a{n}')"));
        let model = world.model.borrow();
        ids.push(
            model
                .find_first_child(gui, &format!("a{n}"))
                .unwrap()
                .unwrap(),
        );
    }
    world.assert_no_errors();
    (world, ids)
}

#[test]
fn an_adornment_tells_of_the_pointer_and_takes_the_press() {
    let (world, ids) = world(&["BoxHandleAdornment"]);
    let handle = square(ids[0], Grip::Whole, [0.0, 0.0, -10.0], HandleDepth::Hidden);
    world.runtime.set_handles(vec![handle]);
    world.frame(&[at(3.0, 0.0), DOWN, UP]);
    world.frame(&[at(0.5, 0.5), DOWN]);
    world.frame(&[at(0.0, 0.0), UP]);
    // It is let go of beside it, which it is not told.
    world.frame(&[DOWN, at(3.0, 0.0), UP]);
    world.assert_no_errors();
    let began = "began MouseButton1";
    assert_eq!(
        world.lines(),
        [
            format!("{began} false").as_str(),
            "a0 MouseEnter",
            "a0 MouseButton1Down",
            &format!("{began} true"),
            "a0 MouseButton1Up",
            "a0 MouseButton1Down",
            &format!("{began} true"),
            "a0 MouseLeave",
        ]
    );
}

#[test]
fn a_handle_is_pulled_along_its_axis_from_where_it_was_pressed() {
    let (world, ids) = world(&["Handles"]);
    let mut handle = square(
        ids[0],
        Grip::Face(0),
        [2.0, 0.0, -10.0],
        HandleDepth::Hidden,
    );
    let (from, right) = ([2.0, 0.0, -10.0], [1.0, 0.0, 0.0]);
    handle.at = CFrame::look_along(from, right, [0.0, 1.0, 0.0]);
    world.runtime.set_handles(vec![handle.clone()]);
    world.frame(&[at(2.5, 0.0), DOWN]);
    // The part follows, as a script that heeds the pull has it.
    handle.at.position = [4.0, 0.0, -10.0];
    world.runtime.set_handles(vec![handle]);
    world.frame(&[at(5.5, 0.0)]);
    world.frame(&[at(-0.5, 0.0), UP]);
    world.assert_no_errors();
    let lines = world.lines();
    assert_eq!(
        lines[..4],
        [
            "a0 MouseEnter Right",
            "a0 MouseButton1Down Right",
            "began MouseButton1 true",
            "a0 MouseDrag Right 3.00",
        ]
    );
    // It is let go of where no handle is, and is told all the same.
    assert_eq!(
        lines[4..],
        [
            "a0 MouseDrag Right -3.00",
            "a0 MouseButton1Up Right",
            "a0 MouseLeave Right",
        ]
    );
}

#[test]
fn a_ring_is_turned_about_its_axis_past_half_a_turn() {
    let (world, ids) = world(&["ArcHandles"]);
    let mut handle = square(
        ids[0],
        Grip::Ring(2),
        [0.0, 0.0, -10.0],
        HandleDepth::Hidden,
    );
    // Its axis is +Z, towards the camera, so anticlockwise is the way it turns.
    handle.at = CFrame::look_along([0.0, 0.0, -10.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
    world.runtime.set_handles(vec![handle]);
    world.frame(&[at(0.5, 0.0), DOWN]);
    world.frame(&[at(0.0, 1.5)]);
    world.frame(&[at(-1.0, 0.0)]);
    world.frame(&[at(0.0, -1.0), UP]);
    world.assert_no_errors();
    let lines = world.lines();
    let drags: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("a0 MouseDrag "))
        .collect();
    assert_eq!(drags, ["Z 1.57 1.00", "Z 3.14 0.50", "Z 4.71 0.50"]);
}

/// A wall seven studs before the camera.
struct Wall(InstanceId);

impl PartWorld for Wall {
    fn cast(
        &self,
        _: &DataModel,
        from: [f32; 3],
        way: [f32; 3],
        filter: &Filter,
    ) -> Option<PartHit> {
        (!(filter.skip)(self.0)).then(|| {
            let long = way.iter().map(|n| n * n).sum::<f32>().sqrt();
            let distance = (-7.0 - from[2]) / way[2] * long;
            PartHit {
                part: self.0,
                material: None,
                distance,
                point: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
            }
        })
    }
}

#[test]
fn the_pointer_finds_what_is_seen() {
    let (world, ids) = world(&["BoxHandleAdornment"; 4]);
    let of = |n: usize, z: f32, depth| square(ids[n], Grip::Whole, [0.0, 0.0, z], depth);
    let under = |handles: Vec<Handle>| {
        // Away, then onto what there is now.
        world.frame(&[at(9.0, 9.0)]);
        world.clear();
        world.runtime.set_handles(handles);
        world.frame(&[at(0.0, 0.0)]);
        world.assert_no_errors();
        let lines = world.lines();
        lines.first().map(|line| line[..2].to_owned())
    };
    let hidden = HandleDepth::Hidden;
    let (far, near) = (of(0, -10.0, hidden), of(1, -5.0, hidden));
    let found = under(vec![near.clone(), far.clone()]);
    assert_eq!(found.as_deref(), Some("a1"), "the nearest");
    let top = |n, z, order| of(n, z, HandleDepth::OnTop(order));
    let found = under(vec![near.clone(), top(2, -10.0, 2), top(3, -8.0, 1)]);
    assert_eq!(found.as_deref(), Some("a2"), "the uppermost");

    let wall = world.add("Part", "Wall", world.service("Workspace"));
    world.runtime.set_world(Rc::new(Wall(wall)));
    assert_eq!(under(vec![far.clone()]), None, "behind the wall");
    assert_eq!(under(vec![near]).as_deref(), Some("a1"), "before it");
    let through = of(3, -10.0, HandleDepth::Through);
    let found = under(vec![far.clone(), through]);
    assert_eq!(found.as_deref(), Some("a3"), "seen through it");
    let glass = Value::Number(0.5);
    let mut model = world.model.borrow_mut();
    model.set(wall, "Transparency", glass).unwrap();
    drop(model);
    assert_eq!(under(vec![far.clone()]).as_deref(), Some("a0"), "glass");

    // Seen from behind it is not drawn.
    let mut turned = far.clone();
    turned.triangles.iter_mut().for_each(|t| t.reverse());
    assert_eq!(under(vec![turned]), None);
    // A line is as wide as its pixels.
    let mut line = far.clone();
    line.triangles.clear();
    let ends = ([-3.0, 0.05, -10.0], [3.0, 0.05, -10.0]);
    line.lines = vec![(ends.0, ends.1, 6.0)];
    assert_eq!(under(vec![line.clone()]).as_deref(), Some("a0"));
    line.lines[0].2 = 3.0;
    assert_eq!(under(vec![line]), None);

    // What the interface takes, no handle hears of.
    world.run(
        r#"
        local screen = Instance.new("ScreenGui", _G.gui)
        local button = Instance.new("TextButton", screen)
        button.Position = UDim2.fromOffset(300, 100)
        button.Size = UDim2.fromOffset(200, 300)
        "#,
    );
    assert_eq!(under(vec![far]), None, "under a button");
}

#[test]
fn a_finger_presses_and_pulls_as_the_mouse_does() {
    let (world, ids) = world(&["Handles"]);
    let mut handle = square(
        ids[0],
        Grip::Face(1),
        [0.0, 0.0, -10.0],
        HandleDepth::Hidden,
    );
    let up = [0.0, 1.0, 0.0];
    handle.at = CFrame::look_along([0.0, 0.0, -10.0], up, [1.0, 0.0, 0.0]);
    world.runtime.set_handles(vec![handle]);
    let finger = |id, phase, y: f32| InputEvent::Touch {
        id,
        phase,
        position: [400.0, 300.0 - y * STUD],
    };
    world.frame(&[finger(7, TouchPhase::Began, 0.0)]);
    // Another finger pulls nothing.
    world.frame(&[
        finger(8, TouchPhase::Began, 5.0),
        finger(8, TouchPhase::Moved, 6.0),
    ]);
    world.frame(&[finger(7, TouchPhase::Moved, 2.0)]);
    world.frame(&[finger(7, TouchPhase::Ended, 2.0)]);
    world.frame(&[]);
    world.assert_no_errors();
    let lines = world.lines();
    assert_eq!(
        lines,
        [
            "a0 MouseEnter Top",
            "a0 MouseButton1Down Top",
            "began Touch true",
            "began Touch false",
            "a0 MouseDrag Top 2.00",
            "a0 MouseButton1Up Top",
            "a0 MouseLeave Top",
        ]
    );
}

#[test]
fn a_handle_comes_under_a_pointer_that_stands_still_and_is_let_go_of_with_the_window() {
    let (world, ids) = world(&["Handles"]);
    let handle = square(
        ids[0],
        Grip::Face(2),
        [0.0, 0.0, -10.0],
        HandleDepth::Hidden,
    );
    world.runtime.set_handles(vec![handle.clone()]);
    world.frame(&[]);
    assert!(world.lines().is_empty(), "there is no pointer yet");
    world.runtime.set_handles(Vec::new());
    world.frame(&[at(0.0, 0.0)]);
    world.runtime.set_handles(vec![handle]);
    world.frame(&[]);
    world.frame(&[DOWN]);
    world.frame(&[InputEvent::FocusLost]);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "a0 MouseEnter Back",
            "a0 MouseButton1Down Back",
            "began MouseButton1 true",
            "a0 MouseButton1Up Back",
            "a0 MouseLeave Back",
        ]
    );
}
