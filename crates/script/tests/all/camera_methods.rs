//! What a `Camera` answers: points and pixels, its linked properties, and the older ways
//! of moving one.

mod support;

use support::World;

#[test]
fn a_point_and_a_pixel_are_each_others() {
    let world = World::played();
    let lines = world.printed(
        r#"
        local c = workspace.CurrentCamera
        c.CFrame = CFrame.new(0, 0, 0)
        local p, seen = c:WorldToViewportPoint(Vector3.new(0, 0, -10))
        print(p, seen)
        print(c:WorldToScreenPoint(Vector3.new(0, 0, -10)))
        print(select(2, c:WorldToViewportPoint(Vector3.new(0, 0, 10))))
        local r = c:ViewportPointToRay(400, 300, 5)
        print(r.Origin, r.Direction)
        print(c:ScreenPointToRay(400, 242).Direction)
        "#,
    );
    assert_eq!(
        lines,
        [
            "400, 300, 10 true",
            "400, 242, 10 true",
            "false",
            "0, 0, -5 0, 0, -1",
            "0, 0, -1",
        ]
    );
}

#[test]
fn the_fields_of_view_go_together() {
    let world = World::played();
    let lines = world.printed(
        r#"
        local c = workspace.CurrentCamera
        local function show() print(math.round(c.FieldOfView), math.round(c.DiagonalFieldOfView),
            math.round(c.MaxAxisFieldOfView)) end
        show()
        c.MaxAxisFieldOfView = 90
        show()
        c.FieldOfView = 500
        print(c.FieldOfView, c.NearPlaneZ)
        c.MaxAxisFieldOfView = 90
        c.FieldOfViewMode = Enum.FieldOfViewMode.MaxAxis
        "#,
    );
    assert_eq!(lines, ["70 99 86", "74 103 90", "120 -0.5"]);
    world.runtime.set_viewport_size([600.0, 600.0]);
    let lines = world.printed(
        "local c = workspace.CurrentCamera print(math.round(c.FieldOfView), math.round(c.MaxAxisFieldOfView))",
    );
    assert_eq!(lines, ["90 90"]);
}

#[test]
fn an_orthographic_camera_looks_the_same_way_through_every_pixel() {
    let world = World::played();
    let lines = world.printed(
        r#"
        local c = workspace.CurrentCamera
        c.CFrame = CFrame.new(0, 0, 0)
        c.ProjectionType = Enum.ProjectionType.Orthographic
        c.OrthographicSize = 60
        local r = c:ViewportPointToRay(0, 0)
        print(r.Origin, r.Direction)
        print(c:WorldToViewportPoint(Vector3.new(0, 15, -500)))
        "#,
    );
    assert_eq!(lines, ["-40, 30, 0 0, 0, -1", "400, 150, 500 true"]);
    let view = world.runtime.camera().unwrap();
    assert_eq!((view.parallel, view.takes_in), (Some(30.0), [1.0; 2]));
    assert_eq!(view.cframe.position, [0.0; 3]);
}

#[test]
fn a_stretched_view_takes_in_less_across() {
    let world = World::played();
    let lines = world.printed(
        r#"
        local c = workspace.CurrentCamera
        c.CFrame = CFrame.new(0, 0, 0)
        c.FieldOfView = 90
        c.ViewStretch = 2
        print(c:WorldToViewportPoint(Vector3.new(5, 5, -20)))
        "#,
    );
    // Twice as far from the middle as up, on a picture of 800 by 600.
    assert_eq!(lines, ["550, 225, 20 true"]);
    assert_eq!(world.runtime.camera().unwrap().takes_in, [0.5, 1.0]);
}

#[test]
fn a_camera_travels_only_while_it_is_scriptable() {
    let world = World::played();
    world.run(
        r#"
        local c = workspace.CurrentCamera
        c.CameraType = Enum.CameraType.Custom
        print(pcall(c.Interpolate, c, CFrame.new(), CFrame.new(), 1))
        c.CameraType = Enum.CameraType.Scriptable
        c.CFrame, c.Focus = CFrame.new(0, 0, 0), CFrame.new(0, 0, -10)
        c:SetRoll(1)
        print(c:GetRoll(), c:GetRenderCFrame() == c.CFrame)
        c.InterpolationFinished:Connect(function() print("there", c.CFrame.Position) end)
        c:Interpolate(CFrame.new(10, 0, 0), CFrame.new(10, 0, -10), 0.5)
        "#,
    );
    for _ in 0..15 {
        world.frame(&[]);
    }
    world.run("print(math.round(workspace.CurrentCamera.CFrame.X))");
    for _ in 0..16 {
        world.frame(&[]);
    }
    world.run(
        r#"
        local c = workspace.CurrentCamera
        c.CameraType = Enum.CameraType.Fixed
        print(c:GetRoll())
        c.CFrame = CFrame.lookAt(Vector3.new(0, 0, 10), Vector3.zero)
        c.Focus = CFrame.new()
        c:PanUnits(2)
        print(math.round(c.CFrame.X), math.round(c.CFrame.Z), c:TiltUnits(1), c:TiltUnits(20))
        c:ZoomToExtents(CFrame.new(), Vector3.new(4, 4, 4))
        print(c.CFrame.Position.Magnitude > 4)
        "#,
    );
    world.assert_no_errors();
    let lines = world.lines();
    assert!(lines[0].starts_with("false"), "{lines:?}");
    assert_eq!(
        lines[1..],
        [
            "1 false",
            "5",
            "there 10, 0, 0",
            "0",
            "10 0 false true",
            "true"
        ]
    );
}

#[test]
fn the_workspace_keeps_one_camera_and_a_camera_its_subject() {
    let world = World::played();
    let lines = world.printed(
        r#"
        local old = workspace.CurrentCamera
        local part = Instance.new("Part", workspace)
        old.CameraSubject = part
        old.CameraSubject = nil
        print(old.CameraSubject)
        local new = Instance.new("Camera")
        new.Parent = workspace
        workspace.CurrentCamera = new
        print(old.Parent, new.Parent, workspace.CurrentCamera == new)
        "#,
    );
    assert_eq!(lines, ["Part", "nil Workspace true"]);
}
