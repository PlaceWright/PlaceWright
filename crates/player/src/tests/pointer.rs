//! Which pointer the picture is to hold, and the handles it finds there.

use placewright_pack::Side;
use placewright_roles::BUILD_ID;
use placewright_scene::images::ImageFeed;
use placewright_script::{MouseBehavior, MouseButton};
use placewright_starter::defaults::Wanted;
use placewright_view::{Display, Mouse, WorldView};

use super::*;

#[test]
fn a_pointer_of_the_games_is_drawn_by_its_middle_and_ours_only_while_held() {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    let run = |source: &str| pair.client.runtime.run_source("test", source);
    let loader = placewright_assets::built_in(BUILD_ID, Side::Client).unwrap();
    let mut world = WorldView::new(Some(ImageFeed::new(loader)));
    let mut mouse = Mouse::default();
    mouse.moved([100.0, 80.0]);
    // Free, it is the system's.
    assert_eq!(
        world.pointer(&pair.client, &mouse, Display::default()),
        None
    );
    assert_eq!(world.worn(&pair.client), "placewright://cursors/arrow");
    // Held where it is, as while the right button turns the camera, the picture has the
    // same arrow in the same place, as large.
    mouse.follow(MouseBehavior::LockCurrentPosition, [300.0, 200.0]);
    let held = world
        .pointer(&pair.client, &mouse, Display::default())
        .unwrap();
    let worn = |scale| {
        let mut ours = placewright_scene::cursors::all(scale).into_iter();
        ours.find(|(name, ..)| *name == "placewright://cursors/arrow")
            .unwrap()
    };
    let (name, image, hot) = worn(1.0);
    assert_eq!(&*held.image, name);
    assert_eq!(held.size, [image.width() as f32, image.height() as f32]);
    let point = [0, 1].map(|axis| held.position[axis] + hot[axis] as f32);
    assert_eq!(point, [100.0, 80.0]);
    // On a display that shows things larger it is larger too, its point in the same place.
    let large = world
        .pointer(&pair.client, &mouse, Display::new(1.75))
        .unwrap();
    let (_, image, hot) = worn(1.75);
    assert_eq!((large.size, image.width()), ([image.width() as f32; 2], 43));
    let point = [0, 1].map(|axis| large.position[axis] + hot[axis] as f32);
    assert_eq!(point, [175.0, 140.0]);
    // Held at the middle, as in first person, there is no arrow, and the game's own
    // setting stays as it was. An image that a script chose shows, as mouse lock's does.
    mouse.follow(MouseBehavior::LockCenter, [300.0, 200.0]);
    assert_eq!(
        world.pointer(&pair.client, &mouse, Display::default()),
        None
    );
    assert!(pair.client.runtime.mouse_icon_enabled());
    run("game:GetService('UserInputService').MouseIcon = 'placewright://cursors/mouse-lock'");
    let ring = world
        .pointer(&pair.client, &mouse, Display::default())
        .unwrap();
    assert_eq!((ring.position, ring.size), ([284.0, 184.0], [32.0; 2]));

    mouse.follow(MouseBehavior::Default, [300.0, 200.0]);
    mouse.moved([100.0, 80.0]);
    run("game:GetService('UserInputService').MouseIcon = 'placewright://keys/buttona'");
    // The system's stands in until the image has come.
    assert_eq!(
        world.pointer(&pair.client, &mouse, Display::default()),
        None
    );
    world.images.as_mut().unwrap().poll(0.0);
    let drawn = world
        .pointer(&pair.client, &mouse, Display::default())
        .unwrap();
    assert_eq!((drawn.position, drawn.size), ([68.0, 48.0], [64.0; 2]));

    run("game:GetService('UserInputService').MouseIconEnabled = false");
    assert_eq!(
        world.pointer(&pair.client, &mouse, Display::default()),
        None
    );
}

#[test]
fn a_handle_is_pressed_where_the_picture_shows_it() {
    let mut pair = Pair::new();
    pair.join();
    pair.client.runtime.set_viewport_size([800.0, 600.0]);
    let run = |pair: &Pair, source: &str| pair.client.runtime.run_source("test", source);
    run(
        &pair,
        r#"
        local camera = workspace.CurrentCamera
        camera.CameraType = Enum.CameraType.Scriptable
        camera.CFrame = CFrame.new(0, 500, 10)
        local part = Instance.new("Part")
        part.Anchored = true
        part.Size = Vector3.new(2, 2, 2)
        part.Position = Vector3.new(0, 500, 0)
        part.Parent = workspace
        local handles = Instance.new("Handles")
        handles.Adornee = part
        handles.Parent = game:GetService("Players").LocalPlayer:WaitForChild("PlayerGui")
        _G.told = {}
        handles.MouseButton1Down:Connect(function(face) table.insert(_G.told, face.Name) end)
        handles.MouseDrag:Connect(function(face, far) table.insert(_G.told, math.round(far)) end)
        "#,
    );
    let mut world = WorldView::new(None);
    pair.frames(1);
    let camera = placewright_view::camera(&pair.client).unwrap();
    world.still(&pair.client, camera);
    let to = |x: f32| {
        // A stud ten studs away takes up this many pixels.
        let stud = 300.0 / (10.0 * 35.0_f32.to_radians().tan());
        InputEvent::MouseMove {
            position: [400.0 + x * stud, 300.0],
            delta: [1.0, 0.0],
        }
    };
    // It stands off the part by 2.5 times its own size, 3% of half the picture's height.
    let gap = 10.0 * 35.0_f32.to_radians().tan() * 0.03 * 2.5;
    for event in [
        to(1.0 + gap),
        InputEvent::MouseButtonDown(MouseButton::Left),
        to(5.0 + gap),
    ] {
        pair.client.runtime.push_input(event);
    }
    pair.frames(1);
    run(&pair, "workspace.Name = table.concat(_G.told, ' ')");
    let model = pair.client.runtime.model().borrow();
    let workspace = model.service("Workspace").unwrap();
    assert_eq!(&*model.name(workspace).unwrap(), "Right 4");
}
