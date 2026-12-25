//! The current camera: scripts move it, the host reads it back to draw.

mod support;

use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_script::{InputEvent, Key};
use support::{World, STEP};

/// A world whose workspace has a camera named as its current one, as a place file has.
fn world_with_camera(world: World) -> World {
    let workspace = world.service("Workspace");
    let camera = world.add("Camera", "Camera", workspace);
    {
        let mut model = world.model.borrow_mut();
        model
            .set(workspace, "CurrentCamera", Value::Instance(Some(camera)))
            .unwrap();
        model.take_pending();
    }
    world
}

#[test]
fn the_host_reads_the_camera_a_place_names() {
    let world = world_with_camera(World::new());
    let view = world.runtime.camera().expect("a current camera");
    assert_eq!(view.cframe, CFrame::from_position([0.0, 20.0, 20.0]));
    assert_eq!(view.field_of_view, 70.0);
    assert_eq!(
        world.model.borrow().full_name(view.instance).unwrap(),
        "Workspace.Camera"
    );
}

#[test]
fn a_script_on_render_stepped_moves_the_camera_the_host_reads() {
    for world in [World::new(), World::immediate()] {
        let world = world_with_camera(world);
        world.run(
            r#"
            local RunService = game:GetService("RunService")
            local UIS = game:GetService("UserInputService")
            local camera = workspace.CurrentCamera
            camera.CameraType = Enum.CameraType.Scriptable
            local position = Vector3.new(0, 5, 10)
            RunService.RenderStepped:Connect(function(dt)
                if UIS:IsKeyDown(Enum.KeyCode.W) then
                    position += Vector3.new(0, 0, -60) * dt
                end
                camera.CFrame = CFrame.lookAt(position, Vector3.new(0, 5, -100))
                camera.Focus = CFrame.new(0, 5, -100)
                camera.FieldOfView = 90
            end)
        "#,
        );
        // Nothing has run a frame yet: the camera is where the place left it.
        let before = world.runtime.camera().unwrap();
        assert_eq!(before.cframe.position, [0.0, 20.0, 20.0]);

        world.runtime.render_step(STEP);
        let still = world.runtime.camera().unwrap();
        assert_eq!(still.cframe.position, [0.0, 5.0, 10.0]);
        assert_eq!(still.cframe.look_vector(), [0.0, 0.0, -1.0]);
        assert_eq!(still.field_of_view, 90.0);

        // The key is delivered before RenderStepped of the same frame.
        world.runtime.push_input(InputEvent::KeyDown(Key::W));
        world.runtime.render_step(0.5);
        let moved = world.runtime.camera().unwrap();
        assert_eq!(moved.cframe.position, [0.0, 5.0, -20.0]);
        assert_eq!(moved.instance, before.instance);
        world.assert_no_errors();
    }
}

#[test]
fn the_camera_properties_read_and_write_from_a_script() {
    let world = world_with_camera(World::new());
    let part = world.add("Part", "Subject", world.service("Workspace"));
    world.run(
        r#"
        local camera = workspace.CurrentCamera
        print(camera.ClassName, camera.CFrame.Position, camera.Focus.Position, camera.FieldOfView)
        print(camera.CameraType, camera.CameraSubject, camera.ViewportSize)
        camera.CameraSubject = workspace.Subject
        camera.CameraType = "Scriptable"
        camera.CFrame = CFrame.new(1, 2, 3) * CFrame.Angles(0, math.pi, 0)
        print(camera.CameraType, camera.CameraSubject, camera.CFrame.LookVector:FuzzyEq(Vector3.zAxis))
        print(pcall(function() camera.ViewportSize = Vector2.new(3, 4) end))
    "#,
    );
    assert_eq!(
        world.lines(),
        [
            "Camera 0, 20, 20 0, 0, -5 70",
            "Enum.CameraType.Fixed nil 1, 1",
            "Enum.CameraType.Scriptable Subject true",
            "false test:9: Unable to assign property ViewportSize. Property is read only",
        ]
    );
    let model = world.model.borrow();
    let camera = world.runtime.camera().unwrap().instance;
    assert_eq!(
        model.get(camera, "CameraSubject").unwrap(),
        Value::Instance(Some(part))
    );
}

#[test]
fn the_host_sets_the_viewport_size_and_scripts_hear_of_it() {
    for world in [World::new(), World::immediate()] {
        let world = world_with_camera(world);
        world.run(
            r#"
            local camera = workspace.CurrentCamera
            camera:GetPropertyChangedSignal("ViewportSize"):Connect(function()
                print("viewport", camera.ViewportSize)
            end)
        "#,
        );
        world.runtime.set_viewport_size([1280.0, 720.0]);
        world.runtime.render_step(STEP);
        // The same size again changes nothing.
        world.runtime.set_viewport_size([1280.0, 720.0]);
        world.runtime.render_step(STEP);
        world.runtime.set_viewport_size([800.0, 600.0]);
        world.runtime.render_step(STEP);
        assert_eq!(world.lines(), ["viewport 1280, 720", "viewport 800, 600"]);
        world.assert_no_errors();
    }
}

#[test]
fn a_workspace_without_a_current_camera_has_none_until_the_host_reports_a_size() {
    let world = World::new();
    assert_eq!(world.runtime.camera(), None);
    world.run("print(workspace.CurrentCamera)");

    world.runtime.set_viewport_size([640.0, 480.0]);
    let view = world.runtime.camera().expect("a camera was made");
    world.run(
        r#"
        local camera = workspace.CurrentCamera
        print(camera:GetFullName(), camera.ViewportSize, camera.FieldOfView)
    "#,
    );
    assert_eq!(world.lines(), ["nil", "Workspace.Camera 640, 480 70"]);
    // A second report keeps the camera.
    world.runtime.set_viewport_size([641.0, 480.0]);
    assert_eq!(world.runtime.camera().unwrap().instance, view.instance);
}

#[test]
fn a_camera_already_in_the_workspace_becomes_the_current_one() {
    let world = World::new();
    let camera = world.add("Camera", "Mine", world.service("Workspace"));
    assert_eq!(world.runtime.camera(), None);
    world.runtime.set_viewport_size([640.0, 480.0]);
    assert_eq!(world.runtime.camera().unwrap().instance, camera);
}

#[test]
fn a_script_can_name_another_camera_as_the_current_one() {
    let world = world_with_camera(World::new());
    world.run(
        r#"
        local other = Instance.new("Camera")
        other.Name = "Other"
        other.CFrame = CFrame.new(7, 8, 9)
        other.Parent = workspace
        workspace.CurrentCamera = other
    "#,
    );
    let view = world.runtime.camera().unwrap();
    assert_eq!(view.cframe.position, [7.0, 8.0, 9.0]);
    world.run("workspace.CurrentCamera:Destroy() workspace.CurrentCamera = nil");
    assert_eq!(world.runtime.camera(), None);
    world.assert_no_errors();
}
