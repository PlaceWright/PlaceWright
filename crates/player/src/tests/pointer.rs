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
    mouse.follow(MouseBehavior::LockCenter, [300.0, 200.0]);
    let held = world.pointer(&pair.client, &mouse).unwrap();
    assert_eq!(&*held.image, "placewright://cursors/arrow");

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
