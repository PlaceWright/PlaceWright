//! The terrain's water: a ray stops at it unless told to pass, a part less dense than
//! water floats and a denser one sinks, a write to the voxels takes effect at the next
//! sync, and a terrain with no water costs nothing.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, Physics, PhysicsWorld};
use placewright_terrain::{Live, Material, Voxel};

const DT: f64 = 1.0 / 60.0;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/places/04-terrain")
}

/// The terrain place, and its `Terrain`.
fn place() -> (DataModel, InstanceId) {
    let classes = Rc::new(placewright_classdata::class_db());
    let bytes = std::fs::read(folder().join("Terrain.rbxlx")).unwrap();
    let model = placewright_place::load(&bytes, &classes).unwrap();
    let workspace = model.service("Workspace").unwrap();
    let terrain = model
        .find_first_child_of_class(workspace, "Terrain")
        .unwrap()
        .unwrap();
    (model, terrain)
}

fn live(model: &DataModel, terrain: InstanceId) -> Rc<RefCell<Live>> {
    model.attached::<RefCell<Live>>(terrain).unwrap()
}

fn water(liquid: u8) -> Voxel {
    Voxel {
        material: Material::AIR,
        solid: 0,
        liquid,
    }
}

/// A loose block of a material, 4 studs a side, centred at `at`.
fn block(model: &mut DataModel, at: [f32; 3], material: &str) -> InstanceId {
    let workspace = model.service("Workspace").unwrap();
    let block = model.create("Part").unwrap();
    model
        .set(block, "CFrame", Value::CFrame(CFrame::from_position(at)))
        .unwrap();
    model
        .set(block, "Size", Value::Vector3([4.0, 4.0, 4.0]))
        .unwrap();
    let item = model
        .class_db()
        .enum_item("Material", material)
        .unwrap()
        .value;
    model
        .set(block, "Material", Value::enum_item("Material", item))
        .unwrap();
    model.set_parent(block, Some(workspace)).unwrap();
    block
}

fn position(model: &DataModel, part: InstanceId) -> [f32; 3] {
    match model.get(part, "CFrame") {
        Ok(Value::CFrame(cframe)) => cframe.position,
        other => panic!("no CFrame: {other:?}"),
    }
}

/// Each row of Studio's record over water: x, z, the ground and the water's height.
fn rays_over_water() -> Vec<(f32, f32, f32, f32)> {
    let record = std::fs::read_to_string(folder().join("record/rays.csv")).unwrap();
    record
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(',').collect();
            let water = fields.get(4).filter(|f| !f.is_empty())?.parse().ok()?;
            Some((
                fields[0].parse().ok()?,
                fields[1].parse().ok()?,
                fields[2].parse().ok()?,
                water,
            ))
        })
        .collect()
}

#[test]
fn a_ray_stops_at_the_pond_unless_it_ignores_water() {
    let (mut model, terrain) = place();
    let mut physics = Physics::new();
    physics.step(&mut model, DT);
    let rays = rays_over_water();
    assert!(rays.len() > 20, "{}", rays.len());
    let water = Material::WATER.enum_value();
    for (x, z, ground, surface) in rays {
        let from = [x, 200.0, z];
        let down = [0.0, -400.0, 0.0];
        let hit = physics.cast_ray(from, down, &|_| false).unwrap();
        assert_eq!(hit.part, terrain);
        assert_eq!(hit.material, Some(water), "at {x}, {z}");
        assert!(
            (hit.point[1] - surface).abs() <= 0.25,
            "at {x}, {z}: {:?}",
            hit.point
        );
        assert!((hit.distance - (200.0 - hit.point[1])).abs() < 1e-3);
        assert_eq!(hit.normal, [0.0, 1.0, 0.0]);
        // With `IgnoreWater`, the ground under it.
        let hit = physics.cast_ray_with(from, down, &|_| false, true).unwrap();
        assert_ne!(hit.material, Some(water));
        assert!(
            (hit.point[1] - ground).abs() <= 1.0,
            "at {x}, {z}: {:?}",
            hit.point
        );
        // A ray that skips the terrain skips its water.
        assert!(physics.cast_ray(from, down, &|id| id == terrain).is_none());
    }
    // A ray from under the water passes out of it and finds nothing above.
    assert!(physics
        .cast_ray([55.7, -10.0, -12.7], [0.0, 100.0, 0.0], &|_| false)
        .is_none());
    // One across the pond, under its surface, from the bank: it meets the water at
    // the bank's side, short of the middle.
    let hit = physics
        .cast_ray([0.0, 2.0, -12.7], [200.0, 0.0, 0.0], &|_| false)
        .unwrap();
    assert!(hit.point[0] < 55.0, "{:?}", hit.point);
    // Too short to reach the water: nothing.
    assert!(physics
        .cast_ray([55.7, 10.0, -12.7], [0.0, -5.0, 0.0], &|_| false)
        .is_none());
}

#[test]
fn a_wooden_block_floats_and_a_metal_one_sinks() {
    let (mut model, _) = place();
    // Over the deep middle of the pond, whose bottom is 25 studs down and whose top
    // is at 4.
    let wood = block(&mut model, [55.7, 12.0, -12.7], "Wood");
    let plastic = block(&mut model, [55.7, 12.0, -1.7], "Plastic");
    let metal = block(&mut model, [66.7, 12.0, -1.7], "Metal");
    let mut physics = Physics::new();
    for _ in 0..600 {
        physics.step(&mut model, DT);
    }
    // Afloat with as much of itself under the surface as its density against
    // water's: wood 0.35 and plastic 0.7 of its 4 studs.
    let floats = |part, density: f32| {
        let at = position(&model, part);
        let expected = 4.0 - 4.0 * density + 2.0;
        assert!(
            (at[1] - expected).abs() < 0.2,
            "{at:?}, expected {expected}"
        );
    };
    floats(wood, 0.35);
    floats(plastic, 0.7);
    assert!(physics.water_chunks() > 0);
    let metal_at = position(&model, metal);
    assert!(metal_at[1] < -18.0, "{metal_at:?}");
    // Each that floats stays about where it fell in; the metal one slides down the
    // pond's side.
    for (part, x, z) in [(wood, 55.7, -12.7), (plastic, 55.7, -1.7)] {
        let at = position(&model, part);
        assert!((at[0] - x).abs() < 2.0 && (at[2] - z).abs() < 2.0, "{at:?}");
    }
    // Floating still, it is left to sleep.
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    assert!(physics.world().is_asleep(BodyId::Instance(wood)));
    assert!(physics.world().is_asleep(BodyId::Instance(plastic)));
    // A part asleep is not tested: at most the metal one, if it still slides.
    let work = physics.water_work();
    for _ in 0..60 {
        physics.step(&mut model, DT);
    }
    let after = physics.water_work();
    assert!(after.0 - work.0 <= 60 * 8, "{work:?} {after:?}");
}

/// A place whose terrain is a floor of grass, 64 studs square, with its ground at 2,
/// and whatever else is asked for; the physics synced once.
fn floor() -> (DataModel, InstanceId, Physics) {
    let (mut model, terrain) = place();
    // The spawn location stands over the floor: away with it.
    let workspace = model.service("Workspace").unwrap();
    let spawn = model
        .find_first_child_of_class(workspace, "SpawnLocation")
        .unwrap()
        .unwrap();
    model.destroy(spawn).unwrap();
    let mut physics = Physics::new();
    physics.sync(&model);
    {
        let live = live(&model, terrain);
        let mut live = live.borrow_mut();
        let grid = live.grid_mut();
        grid.clear();
        grid.fill([-8, -3, -8], [7, -1, 7], Voxel::full(Material::GRASS));
    }
    physics.sync(&model);
    while physics.terrain_chunks_waiting() > 0 {
        physics.sync(&model);
    }
    physics.step(&mut model, DT);
    (model, terrain, physics)
}

fn down(physics: &Physics, x: f32, z: f32) -> Option<(f32, Option<u32>)> {
    physics
        .cast_ray([x, 50.0, z], [0.0, -100.0, 0.0], &|_| false)
        .map(|hit| (hit.point[1], hit.material))
}

#[test]
fn water_written_to_the_live_grid_takes_effect_after_sync() {
    let (mut model, terrain, mut physics) = floor();
    assert_eq!(physics.water_chunks(), 0);
    assert!(physics.terrain_water().is_none());
    let (ground, _) = down(&physics, -10.0, -10.0).unwrap();
    assert!((ground - 2.0).abs() < 0.01, "{ground}");
    let wood = block(&mut model, [2.0, 30.0, 2.0], "Wood");
    for _ in 0..120 {
        physics.step(&mut model, DT);
    }
    assert!((position(&model, wood)[1] - 4.0).abs() < 0.1);

    // Water three voxels deep over the floor: its top is at 12.
    let live = live(&model, terrain);
    live.borrow_mut()
        .grid_mut()
        .fill([-8, 0, -8], [7, 2, 7], water(255));
    // Not yet: the water is the grid's as of the last sync.
    assert!((down(&physics, -10.0, -10.0).unwrap().0 - 2.0).abs() < 0.01);
    physics.sync(&model);
    let (top, material) = down(&physics, -10.0, -10.0).unwrap();
    assert!((top - 12.0).abs() < 1e-3, "{top}");
    assert_eq!(material, Some(Material::WATER.enum_value()));
    let surface = physics
        .terrain_water()
        .unwrap()
        .surface_over([2.0, 3.0, 2.0])
        .unwrap();
    assert!((surface - 12.0).abs() < 1e-4);

    // The block, asleep on the floor, is woken and floats up.
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    let afloat = position(&model, wood)[1];
    assert!((afloat - (12.0 - 1.4 + 2.0)).abs() < 0.2, "{afloat}");

    // Half full on top: the surface comes down to about a stud over the centre of
    // the top voxel, and the block with it.
    live.borrow_mut()
        .grid_mut()
        .fill([-8, 2, -8], [7, 2, 7], water(128));
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    let lower = 10.0 + 2.0 * 128.0 / 255.0;
    let (top, _) = down(&physics, -10.0, -10.0).unwrap();
    assert!((top - lower).abs() < 1e-3, "{top}");
    let afloat = position(&model, wood)[1];
    assert!((afloat - (lower - 1.4 + 2.0)).abs() < 0.2, "{afloat}");

    // Drained: it settles on the floor again, and nothing more is tested.
    live.borrow_mut()
        .grid_mut()
        .fill([-8, 0, -8], [7, 2, 7], Voxel::EMPTY);
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    assert!((position(&model, wood)[1] - 4.0).abs() < 0.1);
    assert_eq!(physics.water_chunks(), 0);
    let work = physics.water_work();
    physics.step(&mut model, DT);
    assert_eq!(physics.water_work(), work);
}

#[test]
fn a_terrain_with_no_water_costs_nothing() {
    let (mut model, _, mut physics) = floor();
    for i in 0..20 {
        let x = (i % 5) as f32 * 6.0 - 12.0;
        let z = (i / 5) as f32 * 6.0 - 12.0;
        block(&mut model, [x, 10.0, z], "Plastic");
    }
    for _ in 0..120 {
        physics.step(&mut model, DT);
    }
    assert_eq!(physics.water_chunks(), 0);
    assert_eq!(physics.water_work(), (0, 0));

    // On the terrain place, which has a pond, parts far from it cost nothing either.
    let (mut model, _) = place();
    let mut physics = Physics::new();
    for i in 0..20 {
        let x = 300.0 + (i % 5) as f32 * 6.0;
        let z = 300.0 + (i / 5) as f32 * 6.0;
        block(&mut model, [x, 20.0, z], "Plastic");
    }
    for _ in 0..120 {
        physics.step(&mut model, DT);
    }
    assert!(physics.water_chunks() > 0);
    assert_eq!(physics.water_work(), (0, 0));
}
