//! Which pointer the picture is to hold.

use placewright_pack::Side;
use placewright_roles::BUILD_ID;
use placewright_scene::images::ImageFeed;
use placewright_script::MouseBehavior;
use placewright_starter::defaults::Wanted;
use placewright_view::{Mouse, WorldView};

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
    assert_eq!(world.pointer(&pair.client, &mouse), None);
    assert_eq!(
        world.worn(&pair.client).unwrap().0,
        "placewright://cursors/arrow"
    );
    // Held where it is, as while the right button turns the camera, the picture has the
    // same arrow in the same place, as large.
    mouse.follow(MouseBehavior::LockCurrentPosition, [300.0, 200.0]);
    let held = world.pointer(&pair.client, &mouse).unwrap();
    let (name, image, hot) = world.worn(&pair.client).unwrap();
    assert_eq!(&*held.image, *name);
    assert_eq!(held.size, [image.width() as f32, image.height() as f32]);
    let point = [0, 1].map(|axis| held.position[axis] + hot[axis] as f32);
    assert_eq!(point, [100.0, 80.0]);
    // Held at the middle, as in first person, there is no arrow, and the game's own
    // setting stays as it was. An image that a script chose shows, as mouse lock's does.
    mouse.follow(MouseBehavior::LockCenter, [300.0, 200.0]);
    assert_eq!(world.pointer(&pair.client, &mouse), None);
    assert!(pair.client.runtime.mouse_icon_enabled());
    run("game:GetService('UserInputService').MouseIcon = 'placewright://cursors/mouse-lock'");
    let ring = world.pointer(&pair.client, &mouse).unwrap();
    assert_eq!((ring.position, ring.size), ([284.0, 184.0], [32.0; 2]));

    mouse.follow(MouseBehavior::Default, [300.0, 200.0]);
    mouse.moved([100.0, 80.0]);
    run("game:GetService('UserInputService').MouseIcon = 'placewright://keys/buttona'");
    // The system's stands in until the image has come.
    assert_eq!(world.pointer(&pair.client, &mouse), None);
    world.images.as_mut().unwrap().poll(0.0);
    let drawn = world.pointer(&pair.client, &mouse).unwrap();
    assert_eq!((drawn.position, drawn.size), ([68.0, 48.0], [64.0; 2]));

    run("game:GetService('UserInputService').MouseIconEnabled = false");
    assert_eq!(world.pointer(&pair.client, &mouse), None);
}
