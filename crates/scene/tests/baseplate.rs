//! Blocks and the camera, read from the Baseplate. Skipped when the file is absent.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::DataModel;
use placewright_render::{Color, Face, Tiling, Transform};
use placewright_scene::{blocks, camera, lighting, placeholders, sun_direction};

/// The Baseplate, or `None` with a printed note if the file is not there.
fn baseplate() -> Option<DataModel> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../places/01-baseplate/Baseplate.rbxl");
    match std::fs::read(&path) {
        Ok(bytes) => {
            let classes = Rc::new(placewright_classdata::class_db());
            Some(placewright_place::load(&bytes, &classes).unwrap())
        }
        Err(error) => {
            println!("SKIPPED: cannot read {}: {error}", path.display());
            None
        }
    }
}

#[test]
fn the_baseplate_is_two_blocks_each_with_an_image_on_top() {
    let Some(model) = baseplate() else { return };
    let blocks = blocks(&model);
    assert_eq!(blocks.len(), 2);

    let ground = &blocks[0];
    assert_eq!(ground.size, [2048.0, 16.0, 2048.0]);
    assert_eq!(ground.transform, Transform::at([0.0, -8.0, 0.0]));
    assert_eq!(
        ground.color,
        Color::new(91.0 / 255.0, 91.0 / 255.0, 91.0 / 255.0)
    );
    assert_eq!(ground.transparency, 0.0);
    assert_eq!(ground.surfaces.len(), 1);
    let grid = &ground.surfaces[0];
    assert_eq!(&*grid.image, placeholders::GRID);
    assert_eq!(grid.face, Face::Top);
    assert_eq!(
        grid.tiling,
        Tiling::Repeat {
            studs_per_tile: [8.0, 8.0],
            offset_studs: [0.0, 0.0]
        }
    );
    assert_eq!(grid.tint, Color::new(0.0, 0.0, 0.0));
    assert!((grid.transparency - 0.8).abs() < 1e-6);

    let spawn = &blocks[1];
    assert_eq!(spawn.size, [12.0, 1.0, 12.0]);
    assert_eq!(spawn.transform, Transform::at([0.0, 0.5, 0.0]));
    assert_eq!(spawn.surfaces.len(), 1);
    let mark = &spawn.surfaces[0];
    assert_eq!(&*mark.image, placeholders::SPAWN);
    assert_eq!(mark.face, Face::Top);
    assert_eq!(mark.tiling, Tiling::Stretch);
    assert_eq!(mark.transparency, 0.0);

    let camera = camera(&model).unwrap();
    assert_eq!(camera.field_of_view, 70.0);
}

#[test]
fn the_baseplate_is_lit_by_an_afternoon_sun_under_a_sky() {
    let Some(model) = baseplate() else { return };
    let light = lighting(&model);
    assert_eq!(light.sun_direction, sun_direction(14.5, 0.0));
    assert_eq!(light.brightness, 3.0);
    let grey = Color::new(70.0 / 255.0, 70.0 / 255.0, 70.0 / 255.0);
    assert_eq!(light.ambient, grey);
    assert_eq!(light.outdoor_ambient, grey);
    assert!(light.global_shadows);
    assert!((light.shadow_softness - 0.2).abs() < 1e-6);
    assert_eq!(light.exposure_compensation, 0.0);

    let air = light.atmosphere.unwrap();
    assert!((air.density - 0.3).abs() < 1e-6);
    assert!((air.offset - 0.25).abs() < 1e-6);
    assert_eq!(air.haze, 0.0);

    let sky = light.sky.unwrap();
    for side in [&sky.back, &sky.front, &sky.left, &sky.right] {
        assert_eq!(side.as_deref(), Some(placeholders::SKY_SIDE));
    }
    assert_eq!(sky.up.as_deref(), Some(placeholders::SKY_UP));
    assert_eq!(sky.down.as_deref(), Some(placeholders::SKY_DOWN));
    assert_eq!(sky.sun.as_deref(), Some(placeholders::SUN));
    assert_eq!(sky.moon.as_deref(), Some(placeholders::MOON));
    assert_eq!(sky.sun_angular_size, 11.0);
    assert_eq!(sky.moon_angular_size, 11.0);
    assert_eq!(sky.star_count, 3000);
    assert!(sky.celestial_bodies_shown);
}
