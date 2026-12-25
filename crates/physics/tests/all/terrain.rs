//! The terrain of `fixtures/places/04-terrain` as a body: rays straight down find the
//! ground where Studio's did, a loose block rests on it, and a write to its voxels
//! builds again only the chunks whose mesh changed.
#![allow(clippy::disallowed_types)] // It times the build with the wall clock.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use placewright_core::value::{CFrame, CustomPhysicalProperties};
use placewright_core::{DataModel, EnumKey, InstanceId, Value};
use placewright_physics::{BodyId, Physics, PhysicsWorld, TERRAIN_CHUNKS_PER_SYNC};
use placewright_terrain::{Live, Material, SlotLook, Slots, Voxel, FIRST_CUSTOM};
use placewright_testkit::places::{terrain_place, terrain_rays, TerrainRay};

const DT: f64 = 1.0 / 60.0;

/// The physics of the place, synced and stepped once so that queries see it.
fn physics_of(model: &mut DataModel) -> Physics {
    let mut physics = Physics::new();
    let started = Instant::now();
    physics.sync(model);
    eprintln!("terrain sync took {:?}", started.elapsed());
    physics.step(model, DT);
    physics
}

#[test]
fn rays_down_find_the_ground_and_the_material_studio_found() {
    let (mut model, terrain) = terrain_place();
    let physics = physics_of(&mut model);
    assert!(physics.tracks(terrain));
    let rays = terrain_rays();
    let (mut off, mut named) = (0.0f32, 0);
    // Studio's record of the ground was cast with `IgnoreWater` on.
    for TerrainRay {
        x,
        z,
        ground: y,
        material,
        ..
    } in &rays
    {
        let hit = physics
            .cast_ray_with([*x, 200.0, *z], [0.0, -400.0, 0.0], &|_| false, true)
            .unwrap_or_else(|| panic!("nothing under {x}, {z}"));
        assert_eq!(hit.part, terrain, "at {x}, {z}");
        let error = (hit.point[1] - y).abs();
        assert!(error <= 1.0, "at {x}, {z}: {} against {y}", hit.point[1]);
        off += error;
        assert!(hit.normal[1] > 0.0, "at {x}, {z}: {:?}", hit.normal);
        let found = hit
            .material
            .and_then(Material::from_enum_value)
            .map(Material::name);
        if found == Some(material.as_str()) {
            named += 1;
        }
    }
    let mean = off / rays.len() as f32;
    eprintln!(
        "mean error {mean}, {named} of {} materials right",
        rays.len()
    );
    assert!(mean <= 0.2, "{mean}");
    assert!(named * 10 >= rays.len() * 9, "{named} of {}", rays.len());
}

#[test]
fn a_loose_block_dropped_on_the_flat_rests_on_it() {
    let (mut model, _) = terrain_place();
    let workspace = model.service("Workspace").unwrap();
    let block = model.create("Part").unwrap();
    model
        .set(
            block,
            "CFrame",
            Value::CFrame(CFrame::from_position([300.0, 20.0, 300.0])),
        )
        .unwrap();
    model
        .set(block, "Size", Value::Vector3([4.0, 4.0, 4.0]))
        .unwrap();
    model.set_parent(block, Some(workspace)).unwrap();
    let mut physics = physics_of(&mut model);
    for _ in 0..180 {
        physics.step(&mut model, DT);
    }
    let Ok(Value::CFrame(now)) = model.get(block, "CFrame") else {
        panic!("the block is gone");
    };
    let bottom = now.position[1] - 2.0;
    assert!((bottom - 10.0).abs() < 0.05, "{:?}", now.position);
    assert!(physics.world().is_asleep(BodyId::Instance(block)));
}

/// The terrain's live voxels.
fn live(model: &DataModel, terrain: InstanceId) -> Rc<RefCell<Live>> {
    model.attached::<RefCell<Live>>(terrain).unwrap()
}

/// How many chunks of the grid have ever had a mesh.
fn meshed(model: &DataModel, terrain: InstanceId) -> u64 {
    live(model, terrain)
        .borrow()
        .grid()
        .meshes_changed_since(0)
        .count() as u64
}

/// The height of the first thing straight down from high over a point, if any.
fn ground(physics: &Physics, x: f32, z: f32) -> Option<f32> {
    physics
        .cast_ray([x, 400.0, z], [0.0, -800.0, 0.0], &|_| false)
        .map(|hit| hit.point[1])
}

#[test]
fn the_body_is_built_again_only_when_the_grid_changes() {
    let (mut model, terrain) = terrain_place();
    let mut physics = physics_of(&mut model);
    for _ in 0..3 {
        physics.step(&mut model, DT);
    }
    let all = meshed(&model, terrain);
    assert!(all > 0);
    assert_eq!(physics.terrain_chunk_builds(), all);
    assert_eq!(physics.terrain_chunks_waiting(), 0);
    let Ok(Value::Bytes(grid)) = model.get(terrain, "SmoothGrid") else {
        panic!("no grid");
    };

    // The same bytes again, in a new place: no chunk differs, nothing to do.
    model
        .set(terrain, "SmoothGrid", Value::Bytes(Rc::from(&grid[..])))
        .unwrap();
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_chunk_builds(), all);

    // Bytes that are no grid: no body at once, and no panic.
    model
        .set(
            terrain,
            "SmoothGrid",
            Value::Bytes(Rc::from(&[9u8, 9, 9][..])),
        )
        .unwrap();
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_chunk_builds(), all);
    assert!(!physics.tracks(terrain));
    assert!(physics.terrain_materials().is_none());
    physics.step(&mut model, DT);
    assert!(physics
        .cast_ray([300.0, 200.0, 300.0], [0.0, -400.0, 0.0], &|_| false)
        .is_none());

    // The grid back: a body built new is built whole, in one sync.
    model
        .set(terrain, "SmoothGrid", Value::Bytes(grid))
        .unwrap();
    physics.step(&mut model, DT);
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_chunk_builds(), 2 * all);
    assert_eq!(physics.terrain_chunks_waiting(), 0);
    let hit = physics
        .cast_ray([300.0, 200.0, 300.0], [0.0, -400.0, 0.0], &|_| false)
        .unwrap();
    assert_eq!(hit.part, terrain);
    assert!((hit.point[1] - 10.0).abs() < 0.01, "{:?}", hit.point);

    // Gone from the tree: no body.
    model.destroy(terrain).unwrap();
    physics.step(&mut model, DT);
    assert!(!physics.tracks(terrain));
}

#[test]
fn a_write_to_the_voxels_builds_again_only_the_chunks_it_changed() {
    let (mut model, terrain) = terrain_place();
    let mut physics = physics_of(&mut model);
    let before = physics.terrain_chunk_builds();
    assert!((ground(&physics, 302.0, 302.0).unwrap() - 10.0).abs() < 0.01);

    // A pillar of limestone, which is smooth, on the flat, in the middle of one chunk: voxels 74 to 76
    // along X and Z, 3 to 10 up. Full voxels reach the centre of the empty one
    // above, so its top is at 46 studs.
    let stone = Material::from_name("Limestone").unwrap();
    let live = live(&model, terrain);
    let changed = {
        let mut live = live.borrow_mut();
        let revision = live.grid().revision();
        live.grid_mut()
            .fill([74, 3, 74], [76, 10, 76], Voxel::full(stone));
        live.grid().meshes_changed_since(revision).count() as u64
    };
    assert_eq!(changed, 1);
    // What is where changes at once; the body after the next sync.
    let materials = physics.terrain_materials().unwrap();
    assert_eq!(
        materials.material(BodyId::Instance(terrain), [302.0, 46.0, 302.0]),
        Some(stone.enum_value())
    );
    physics.step(&mut model, DT);
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_chunk_builds(), before + changed);
    let hit = physics
        .cast_ray([302.0, 200.0, 302.0], [0.0, -400.0, 0.0], &|_| false)
        .unwrap();
    assert_eq!(hit.part, terrain);
    assert!((hit.point[1] - 46.0).abs() < 0.01, "{:?}", hit.point);
    assert_eq!(hit.material, Some(stone.enum_value()));
    // The rest of the ground is where it was.
    assert!((ground(&physics, 340.0, 340.0).unwrap() - 10.0).abs() < 0.01);

    // Gone again: the ground is back under it.
    live.borrow_mut()
        .grid_mut()
        .fill([74, 3, 74], [76, 10, 76], Voxel::EMPTY);
    physics.step(&mut model, DT);
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_chunk_builds(), before + 2 * changed);
    assert!((ground(&physics, 302.0, 302.0).unwrap() - 10.0).abs() < 0.01);

    // A sync with nothing written builds nothing.
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_chunk_builds(), before + 2 * changed);
}

#[test]
fn many_chunks_written_at_once_are_built_over_several_syncs() {
    let (mut model, terrain) = terrain_place();
    let mut physics = physics_of(&mut model);
    let before = physics.terrain_chunk_builds();
    let live = live(&model, terrain);
    // A slab of limestone high over the place, 12 by 12 chunks.
    let changed = {
        let mut live = live.borrow_mut();
        let revision = live.grid().revision();
        let stone = Material::from_name("Limestone").unwrap();
        live.grid_mut()
            .fill([-192, 40, -192], [191, 41, 191], Voxel::full(stone));
        live.grid().meshes_changed_since(revision).count()
    };
    assert!(changed > 3 * TERRAIN_CHUNKS_PER_SYNC, "{changed}");
    physics.sync(&model);
    assert_eq!(
        physics.terrain_chunk_builds(),
        before + TERRAIN_CHUNKS_PER_SYNC as u64
    );
    assert_eq!(
        physics.terrain_chunks_waiting(),
        changed - TERRAIN_CHUNKS_PER_SYNC
    );
    let mut syncs = 1;
    while physics.terrain_chunks_waiting() > 0 {
        physics.sync(&model);
        syncs += 1;
    }
    assert_eq!(syncs, changed.div_ceil(TERRAIN_CHUNKS_PER_SYNC));
    assert_eq!(physics.terrain_chunk_builds(), before + changed as u64);
    physics.step(&mut model, DT);
    // The slab is solid everywhere over the place: its top is at the centre of voxel 42.
    for (x, z) in [(-700.0, -700.0), (0.0, 0.0), (300.0, 300.0), (700.0, 700.0)] {
        let top = ground(&physics, x, z).unwrap();
        assert!((top - 170.0).abs() < 0.01, "at {x}, {z}: {top}");
    }
}

#[test]
fn emptying_the_voxels_takes_the_body_away() {
    let (mut model, terrain) = terrain_place();
    let mut physics = physics_of(&mut model);
    assert!(physics.tracks(terrain));
    live(&model, terrain).borrow_mut().grid_mut().clear();
    physics.step(&mut model, DT);
    physics.step(&mut model, DT);
    assert!(!physics.tracks(terrain));
    assert!(physics.terrain_materials().is_none());
    assert_eq!(ground(&physics, 300.0, 300.0), None);
}

#[test]
fn digging_through_the_ground_lets_a_ray_pass() {
    let (mut model, terrain) = terrain_place();
    let mut physics = physics_of(&mut model);
    // Every voxel of a column, as deep and high as the grid goes.
    live(&model, terrain)
        .borrow_mut()
        .grid_mut()
        .fill([72, -256, 72], [79, 255, 79], Voxel::EMPTY);
    physics.step(&mut model, DT);
    physics.step(&mut model, DT);
    assert!(physics.tracks(terrain));
    assert_eq!(ground(&physics, 302.0, 302.0), None);
    assert!((ground(&physics, 340.0, 340.0).unwrap() - 10.0).abs() < 0.01);
}

#[test]
#[ignore = "a timing, for a release build: cargo test --release -p placewright-physics --test all terrain:: -- --ignored --nocapture"]
fn time_a_small_write() {
    let (mut model, terrain) = terrain_place();
    let mut physics = physics_of(&mut model);
    let live = live(&model, terrain);
    let rock = Material::from_name("Rock").unwrap();
    let rounds = 50;
    let started = Instant::now();
    for round in 0..rounds {
        let voxel = if round % 2 == 0 {
            Voxel::full(rock)
        } else {
            Voxel::EMPTY
        };
        live.borrow_mut()
            .grid_mut()
            .fill([74, 3, 74], [76, 10, 76], voxel);
        physics.sync(&model);
    }
    eprintln!("one chunk built again in {:?}", started.elapsed() / rounds);
}

#[test]
fn a_host_that_builds_the_terrain_itself_spreads_it_over_its_budget() {
    let (mut model, terrain) = terrain_place();
    let mut physics = Physics::new();
    physics.leave_terrain_to_host();
    // A sync or a step builds none of it: the host does.
    physics.sync(&model);
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_chunk_builds(), 0);
    let all = physics.terrain_chunks_waiting();
    assert!(all > 20, "{all}");
    let hit = physics.cast_ray([0.0, 400.0, 0.0], [0.0, -800.0, 0.0], &|_| false);
    assert!(hit.is_none_or(|hit| hit.part != terrain));
    // Each call builds as many chunks as the budget allows.
    let mut calls = 0;
    loop {
        let mut left = 9;
        let waiting = physics.build_terrain(&model, &mut || {
            left -= 1;
            left >= 0
        });
        calls += 1;
        let built = physics.terrain_chunk_builds() as usize;
        assert_eq!(built, (calls * 9).min(all));
        assert_eq!(waiting, all - built);
        if waiting == 0 {
            break;
        }
    }
    assert_eq!(calls, all.div_ceil(9));
    // A budget of nothing builds none.
    assert_eq!(physics.build_terrain(&model, &mut || false), 0);
    // Built, it is the same ground the whole build gives.
    let whole = physics_of(&mut model);
    physics.step(&mut model, DT);
    for TerrainRay { x, z, .. } in terrain_rays().into_iter().step_by(7) {
        assert_eq!(ground(&physics, x, z), ground(&whole, x, z), "at {x}, {z}");
    }
}

/// A `MaterialVariant` of grass with a friction of its own, under `MaterialService`.
fn slick_grass(model: &mut DataModel, name: &str, friction: f32) -> InstanceId {
    let service = model.create_service("MaterialService").unwrap();
    let variant = model.create_unchecked("MaterialVariant").unwrap();
    let grass = model
        .class_db()
        .enum_item("Material", EnumKey::Name("Grass"))
        .unwrap()
        .value;
    let made_of = CustomPhysicalProperties {
        friction,
        ..placewright_core::material::physical("Grass")
    };
    let mut set = |name: &str, value| model.set_unchecked(variant, name, value).unwrap();
    set("Name", Value::string(name));
    set("BaseMaterial", Value::enum_item("Material", grass));
    set(
        "CustomPhysicalProperties",
        Value::PhysicalProperties(Some(made_of)),
    );
    model.set_parent(variant, Some(service)).unwrap();
    variant
}

/// Sets which variant `MaterialService` overrides grass with.
fn override_grass(model: &mut DataModel, name: &str) {
    let service = model.service("MaterialService").unwrap();
    model
        .set_unchecked(service, "GrassName", Value::string(name))
        .unwrap();
}

/// How far a block thrown along flat ground slides in two seconds.
fn slides(physics: &mut Physics, model: &mut DataModel, z: f32) -> f32 {
    let workspace = model.service("Workspace").unwrap();
    let block = model.create("Part").unwrap();
    let start = CFrame::from_position([300.0, 10.5, z]);
    model.set(block, "CFrame", Value::CFrame(start)).unwrap();
    let size = Value::Vector3([4.0, 1.0, 4.0]);
    model.set(block, "Size", size).unwrap();
    model.set_parent(block, Some(workspace)).unwrap();
    let speed = Value::Vector3([30.0, 0.0, 0.0]);
    model.set(block, "AssemblyLinearVelocity", speed).unwrap();
    for _ in 0..120 {
        physics.step(model, DT);
    }
    let at = model.read(block).cframe("CFrame").unwrap().position;
    model.destroy(block).unwrap();
    at[0] - 300.0
}

#[test]
fn ground_rubs_as_the_variant_that_overrides_its_material() {
    let (mut model, terrain) = terrain_place();
    let variant = slick_grass(&mut model, "Slick", 0.0);
    let mut physics = physics_of(&mut model);
    let settle = |physics: &mut Physics, model: &mut DataModel| {
        physics.step(model, DT);
        while physics.terrain_chunks_waiting() > 0 {
            physics.step(model, DT);
        }
    };
    let plain = slides(&mut physics, &mut model, 300.0);
    // A variant no override names changes nothing.
    assert!(plain > 1.0 && plain < 25.0, "{plain}");

    let built = physics.terrain_chunk_builds();
    override_grass(&mut model, "Slick");
    settle(&mut physics, &mut model);
    assert!(physics.terrain_chunk_builds() > built);
    let slick = slides(&mut physics, &mut model, 320.0);
    assert!(slick > plain * 1.5, "{slick} against {plain}");
    // It still reads as what it is made from.
    let below = physics
        .cast_ray([300.0, 200.0, 300.0], [0.0, -400.0, 0.0], &|_| false)
        .unwrap();
    assert_eq!(below.material, Some(Material::GRASS.enum_value()));

    // A slot of the place's own that names the variant rubs as plain grass, as in
    // Studio, and so does the default slot once the override is gone.
    {
        let live = live(&model, terrain);
        let mut live = live.borrow_mut();
        let mut slots = live.slots().clone();
        let look = SlotLook {
            base: Material::GRASS,
            variant: "Slick".into(),
            color: [255; 3],
        };
        assert!(slots.set(FIRST_CUSTOM, look));
        live.set_slots(slots);
        live.grid_mut().fill(
            [70, -2, 82],
            [100, 1, 88],
            Voxel::full(Material(FIRST_CUSTOM)),
        );
        let bytes = live.slots_bytes();
        drop(live);
        model
            .set_unchecked(terrain, "Materials", Value::Bytes(bytes))
            .unwrap();
    }
    settle(&mut physics, &mut model);
    let own = slides(&mut physics, &mut model, 340.0);
    assert!((own - plain).abs() < 1.0, "{own} against {plain}");
    model.destroy(variant).unwrap();
    settle(&mut physics, &mut model);
    let after = slides(&mut physics, &mut model, 320.0);
    assert!((after - plain).abs() < 1.0, "{after} against {plain}");
}

#[test]
fn the_slots_a_place_stores_are_read_with_no_script_to_read_them() {
    let (mut model, terrain) = terrain_place();
    let mut slots = Slots::default();
    let look = SlotLook {
        base: Material::from_name("Ice").unwrap(),
        variant: "".into(),
        color: [255; 3],
    };
    assert!(slots.set(FIRST_CUSTOM, look));
    model
        .set_unchecked(terrain, "Materials", Value::Bytes(slots.encode().into()))
        .unwrap();
    let mut physics = physics_of(&mut model);
    live(&model, terrain).borrow_mut().grid_mut().fill(
        [70, 0, 70],
        [80, 1, 80],
        Voxel::full(Material(FIRST_CUSTOM)),
    );
    physics.step(&mut model, DT);
    physics.step(&mut model, DT);
    let hit = physics
        .cast_ray([302.0, 200.0, 302.0], [0.0, -400.0, 0.0], &|_| false)
        .unwrap();
    let ice = Material::from_name("Ice").unwrap();
    assert_eq!(hit.material, Some(ice.enum_value()));
}

#[test]
fn a_part_whose_variant_says_nothing_is_as_the_override_says() {
    let (mut model, _) = terrain_place();
    slick_grass(&mut model, "Slick", 0.05);
    let quiet = slick_grass(&mut model, "Quiet", 0.9);
    let none = Value::PhysicalProperties(None);
    model
        .set_unchecked(quiet, "CustomPhysicalProperties", none)
        .unwrap();
    override_grass(&mut model, "Slick");
    let workspace = model.service("Workspace").unwrap();
    let block = model.create("Part").unwrap();
    let grass = Value::enum_item("Material", Material::GRASS.enum_value());
    model.set(block, "Material", grass).unwrap();
    let quiet = Value::string("Quiet");
    model.set(block, "MaterialVariant", quiet).unwrap();
    model.set_parent(block, Some(workspace)).unwrap();
    let physics = physics_of(&mut model);
    let made_of = physics.surface_of(&model, block);
    assert!((made_of.friction - 0.05).abs() < 1e-6, "{made_of:?}");
}
