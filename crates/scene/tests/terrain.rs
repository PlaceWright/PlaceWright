//! The terrain, read from trees built by hand and from the terrain place.

#![allow(clippy::disallowed_methods)] // A test reads its fixture from disk.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Color, Water, DEFAULT_TERRAIN_COLORS};
use placewright_scene::terrain::{image_id, CHUNKS_PER_READ};
use placewright_scene::TerrainCache;
use placewright_terrain::{Grid, Live, Material, Voxel};

/// A stored grid of one chunk at the origin: its bottom layer of voxels grass, the
/// layer over it `second`, and the rest air.
fn grid(second: u8) -> Vec<u8> {
    let mut bytes = vec![1, 5];
    bytes.extend([0; 12]);
    // A run of 256 voxels of a material: the material with a count byte of 255.
    let runs = |bytes: &mut Vec<u8>, material: u8, voxels: u32| {
        for _ in 0..voxels / 256 {
            bytes.extend([material | 0x80, 255]);
        }
    };
    runs(&mut bytes, 2, 1024);
    runs(&mut bytes, second, 1024);
    runs(&mut bytes, 0, 32 * 32 * 30);
    bytes
}

/// The name of the image on a material's sides.
fn side(terrain: &placewright_render::Terrain, material: usize) -> String {
    terrain.materials[material]
        .side
        .as_ref()
        .map_or(String::new(), |image| image.name.to_string())
}

fn model(smooth_grid: Vec<u8>) -> (DataModel, InstanceId) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    model
        .set(terrain, "SmoothGrid", Value::Bytes(smooth_grid.into()))
        .unwrap();
    (model, terrain)
}

#[test]
fn the_terrain_is_meshed_into_ground_and_water() {
    // Grass under water.
    let (model, _) = model(grid(1));
    let terrain = TerrainCache::new().read(&model).unwrap();
    let (ground, water) = terrain.mesh.triangles();
    assert!(ground > 0 && water > 0, "{ground} {water}");
    let used = terrain.mesh.used_materials();
    assert!(used[0]);
    assert_eq!(used.iter().filter(|used| **used).count(), 1);
    assert_eq!(terrain.materials.len(), 62);
    assert_eq!(side(&terrain, 0), "placewright://terrain/grass");
    assert_eq!(side(&terrain, 20), "placewright://terrain/pavement");
    // The slots a place sets itself are unset: purple, with no image.
    assert!(terrain.materials[21].side.is_none());
    // Unset, the water is as the class has it.
    assert_eq!(terrain.water.transparency, Water::default().transparency);
}

#[test]
fn the_mesh_is_made_again_only_when_the_grid_changes() {
    let (mut model, id) = model(grid(2));
    let mut cache = TerrainCache::new();
    let first = cache.read(&model).unwrap();
    let again = cache.read(&model).unwrap();
    assert!(Rc::ptr_eq(&first.mesh, &again.mesh));
    // The same bytes held anew are the same terrain.
    model
        .set(id, "SmoothGrid", Value::Bytes(grid(2).into()))
        .unwrap();
    assert!(Rc::ptr_eq(&first.mesh, &cache.read(&model).unwrap().mesh));
    let meshed = cache.meshed();
    let revision = first.mesh.revision();
    drop((first, again));
    // Brick over the grass is new: the chunk, and those before it whose meshes hold
    // the faces between, are meshed again.
    model
        .set(id, "SmoothGrid", Value::Bytes(grid(5).into()))
        .unwrap();
    let changed = cache.read(&model).unwrap();
    assert!(changed.mesh.revision() > revision);
    assert!(changed.mesh.used_materials()[3]);
    assert!(cache.meshed() > meshed);
}

#[test]
fn a_grid_that_does_not_read_is_warned_of_and_draws_nothing() {
    let (model, _) = model(vec![9, 9, 9]);
    let mut cache = TerrainCache::new();
    assert!(cache.read(&model).is_none());
    assert!(cache.take_warning().unwrap().contains("terrain"));
    assert!(cache.take_warning().is_none());
    // No terrain at all.
    let mut empty = DataModel::new(Rc::new(placewright_classdata::class_db()));
    empty.create_service("Workspace").unwrap();
    assert!(cache.read(&empty).is_none());
}

#[test]
fn material_colors_and_the_water_are_read() {
    let (mut model, id) = model(grid(1));
    let mut colors = vec![0u8; 6];
    for i in 0..21u8 {
        colors.extend([i, 100, 200]);
    }
    model
        .set(
            id,
            "MaterialColors",
            placewright_classdata::wire::decode_other("MaterialColors", &colors).unwrap(),
        )
        .unwrap();
    model
        .set(id, "WaterColor", Value::Color3([0.1, 0.2, 0.3]))
        .unwrap();
    model
        .set(id, "WaterTransparency", Value::Number(0.5))
        .unwrap();
    model
        .set(id, "WaterReflectance", Value::Number(0.25))
        .unwrap();
    model.set(id, "WaterWaveSize", Value::Number(0.75)).unwrap();
    model
        .set(id, "WaterWaveSpeed", Value::Number(20.0))
        .unwrap();
    let terrain = TerrainCache::new().read(&model).unwrap();
    assert_eq!(
        terrain.materials[3].color,
        Color::new(3.0 / 255.0, 100.0 / 255.0, 200.0 / 255.0)
    );
    assert_eq!(
        terrain.water,
        Water {
            color: Color::new(0.1, 0.2, 0.3),
            transparency: 0.5,
            reflectance: 0.25,
            wave_size: 0.75,
            wave_speed: 20.0,
        }
    );
}

#[test]
fn the_terrain_place_is_grass_brick_and_ice_with_a_pond() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/places/04-terrain/Terrain.rbxlx"
    );
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&std::fs::read(path).unwrap(), &classes).unwrap();
    let terrain = TerrainCache::new().read(&model).unwrap();
    let used = terrain.mesh.used_materials();
    let names: Vec<_> = (0..21)
        .filter(|&i| used[i])
        .map(|i| side(&terrain, i))
        .collect();
    assert_eq!(
        names,
        [image_id("Grass"), image_id("Brick"), image_id("Ice")]
    );
    let (ground, water) = terrain.mesh.triangles();
    assert!(ground > 100_000 && water > 0, "{ground} {water}");
    // The place keeps the default colours and a water of its own.
    assert_eq!(
        terrain.materials[..21]
            .iter()
            .map(|m| m.color)
            .collect::<Vec<_>>(),
        DEFAULT_TERRAIN_COLORS.to_vec()
    );
    assert_eq!(terrain.water.transparency, 0.3);
    assert_eq!(terrain.water.wave_speed, 10.0);
}

/// A floor of grass 4 voxels thick over `side` by `side` chunks from the origin, as a
/// place file stores it.
fn floor(side: i32) -> Vec<u8> {
    let mut grid = Grid::new();
    grid.fill(
        [0, 0, 0],
        [side * 32 - 1, 3, side * 32 - 1],
        Voxel::full(Material::GRASS),
    );
    grid.encode()
}

fn live(model: &DataModel, id: InstanceId) -> Rc<RefCell<Live>> {
    model.attached::<RefCell<Live>>(id).unwrap()
}

/// Puts the current camera at a point.
fn look_from(model: &mut DataModel, at: [f32; 3]) {
    let workspace = model.service("Workspace").unwrap();
    let camera = model.create_unchecked("Camera").unwrap();
    model.set_parent(camera, Some(workspace)).unwrap();
    model
        .set(camera, "CFrame", Value::CFrame(CFrame::from_position(at)))
        .unwrap();
    model
        .set(workspace, "CurrentCamera", Value::Instance(Some(camera)))
        .unwrap();
}

#[test]
fn a_small_write_meshes_only_the_chunks_it_touches() {
    let (model, id) = model(floor(3));
    let mut cache = TerrainCache::new();
    let first = cache.read(&model).unwrap();
    let whole = cache.meshed();
    // Each chunk with ground, and the chunks before them, which hold the faces
    // between.
    assert!(whole >= 9, "{whole}");
    let revision = first.mesh.revision();
    drop(first);

    // A voxel in the middle of the middle chunk.
    let stone = Voxel::full(Material(8));
    live(&model, id)
        .borrow_mut()
        .grid_mut()
        .set([48, 4, 48], stone);
    let after = cache.read(&model).unwrap();
    assert_eq!(cache.meshed(), whole + 1);
    let changed: Vec<_> = after.mesh.changed_since(revision).unwrap().collect();
    assert_eq!(changed, [[1, 0, 1]]);
    drop(after);

    // One at a corner shared by four chunks along the ground touches each of them.
    live(&model, id)
        .borrow_mut()
        .grid_mut()
        .set([64, 4, 64], stone);
    let before = cache.meshed();
    let terrain = cache.read(&model).unwrap();
    assert_eq!(cache.meshed() - before, 4);
    // Nothing written, nothing meshed, and the same mesh handed over.
    let again = cache.read(&model).unwrap();
    assert_eq!(cache.meshed() - before, 4);
    assert!(Rc::ptr_eq(&terrain.mesh, &again.mesh));
    assert_eq!(again.mesh.revision(), terrain.mesh.revision());
}

#[test]
fn many_changed_chunks_are_meshed_nearest_the_camera_first_over_several_reads() {
    let side = 8;
    let (mut model, id) = model(floor(side));
    let eye = [930.0, 20.0, 870.0];
    look_from(&mut model, eye);
    let mut cache = TerrainCache::new();
    // The first read meshes everything at once.
    let mut revision = cache.read(&model).unwrap().mesh.revision();
    assert_eq!(cache.waiting(), 0);

    // A layer over the floor, short of its edges, changes the mesh of each chunk
    // of it and no other.
    let changed: Vec<[i32; 3]> = {
        let live = live(&model, id);
        let mut live = live.borrow_mut();
        let grid = live.grid_mut();
        let since = grid.revision();
        grid.fill(
            [2, 4, 2],
            [side * 32 - 3, 4, side * 32 - 3],
            Voxel::full(Material(8)),
        );
        grid.meshes_changed_since(since).collect()
    };
    assert!(changed.len() > 2 * CHUNKS_PER_READ, "{}", changed.len());
    let away = |at: &[i32; 3]| -> f32 {
        (0..3)
            .map(|a| ((at[a] as f32 + 0.5) * 128.0 - eye[a]).powi(2))
            .sum()
    };

    let mut left = changed.clone();
    let mut reads = 0;
    while !left.is_empty() {
        let terrain = cache.read(&model).unwrap();
        reads += 1;
        let batch: Vec<_> = terrain.mesh.changed_since(revision).unwrap().collect();
        revision = terrain.mesh.revision();
        assert_eq!(batch.len(), CHUNKS_PER_READ.min(left.len()));
        left.retain(|at| !batch.contains(at));
        assert_eq!(cache.waiting(), left.len());
        // None left waiting is nearer than any meshed.
        let farthest = batch.iter().map(away).fold(0.0, f32::max);
        assert!(left.iter().all(|at| away(at) >= farthest));
    }
    assert_eq!(reads, changed.len().div_ceil(CHUNKS_PER_READ));
    // Once drained, a read meshes nothing.
    let meshed = cache.meshed();
    cache.read(&model).unwrap();
    assert_eq!(cache.meshed(), meshed);
}

#[test]
fn a_chunk_emptied_by_a_write_goes_away() {
    let (model, id) = model(floor(2));
    let mut cache = TerrainCache::new();
    let first = cache.read(&model).unwrap();
    assert!(first.mesh.chunk([1, 0, 1]).is_some());
    let chunks = first.mesh.len();
    drop(first);
    // Empty the far chunk, and the ground within two voxels of it whose faces its
    // mesh would hold.
    live(&model, id)
        .borrow_mut()
        .grid_mut()
        .fill([30, 0, 30], [63, 3, 63], Voxel::EMPTY);
    let after = cache.read(&model).unwrap();
    assert!(after.mesh.chunk([1, 0, 1]).is_none());
    assert!(after.mesh.len() < chunks);
    drop(after);
    // Emptying everything leaves nothing to draw, once each chunk has been seen to.
    live(&model, id).borrow_mut().grid_mut().clear();
    let mut reads = 0;
    while cache.read(&model).is_some() {
        reads += 1;
        assert!(reads < 10);
    }
    assert!(cache.read(&model).is_none());
    assert_eq!(cache.waiting(), 0);
}

#[test]
fn new_bytes_for_the_grid_replace_only_the_chunks_that_differ() {
    let (mut model, id) = model(floor(4));
    let mut cache = TerrainCache::new();
    cache.read(&model).unwrap();
    let whole = cache.meshed();
    let mut grid = Grid::decode(&floor(4)).unwrap();
    grid.set([16, 4, 16], Voxel::full(Material(8)));
    model
        .set(id, "SmoothGrid", Value::Bytes(grid.encode().into()))
        .unwrap();
    while {
        cache.read(&model).unwrap();
        cache.waiting() > 0
    } {}
    // The chunk that differs and those round it, not the whole floor.
    let again = cache.meshed() - whole;
    assert!(again > 0 && again < whole / 2, "{again} of {whole}");
}

fn instance(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create_unchecked(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn enum_value(model: &DataModel, enum_name: &str, item: &str) -> Value {
    let found = model
        .class_db()
        .enum_item(enum_name, placewright_core::EnumKey::Name(item))
        .unwrap()
        .value;
    Value::enum_item(enum_name, found)
}

#[test]
fn slots_draw_as_their_base_tinted_or_purple_and_with_variants() {
    use placewright_terrain::{SlotLook, Slots};
    let rock = Material::from_name("Rock").unwrap();
    let mut slots = Slots::default();
    let look = |variant: &str, color: [u8; 3]| SlotLook {
        base: rock,
        variant: variant.to_owned(),
        color,
    };
    slots.set(23, look("", [255, 0, 0]));
    slots.set(24, look("", [0, 255, 0]));
    slots.free(24);
    slots.set(25, look("Mossy", [99, 100, 102]));
    let (mut model, id) = model(grid(23));
    model
        .set(id, "Materials", Value::Bytes(slots.encode().into()))
        .unwrap();
    // A variant of rock with a top of its own, and grass overridden by another.
    let service = model.create_service("MaterialService").unwrap();
    let mossy = instance(&mut model, "MaterialVariant", "Mossy", service);
    let rock_item = enum_value(&model, "Material", "Rock");
    model.set(mossy, "BaseMaterial", rock_item).unwrap();
    model
        .set(
            mossy,
            "ColorMapContent",
            Value::Content(Some("rbxassetid://1".into())),
        )
        .unwrap();
    model
        .set(mossy, "StudsPerTile", Value::Number(8.0))
        .unwrap();
    let top = instance(&mut model, "TerrainDetail", "Top", mossy);
    let face = enum_value(&model, "TerrainFace", "Top");
    model.set(top, "Face", face).unwrap();
    model
        .set(
            top,
            "ColorMapContent",
            Value::Content(Some("rbxassetid://2".into())),
        )
        .unwrap();
    let lush = instance(&mut model, "MaterialVariant", "Lush", service);
    let grass_item = enum_value(&model, "Material", "Grass");
    model.set(lush, "BaseMaterial", grass_item).unwrap();
    model
        .set(lush, "ColorMap", Value::string("rbxassetid://3"))
        .unwrap();
    model
        .set_unchecked(service, "GrassName", Value::string("Lush"))
        .unwrap();

    let terrain = TerrainCache::new().read(&model).unwrap();
    // Slot 23 is drawn as material 21.
    assert!(terrain.mesh.used_materials()[21]);
    let red = &terrain.materials[21];
    assert_eq!(side(&terrain, 21), image_id("Rock"));
    assert_eq!(red.color, Color::new(1.0, 0.0, 0.0));
    assert_eq!(red.base, 6);
    // Freed: bright purple, no image.
    let freed = &terrain.materials[22];
    assert!(freed.side.is_none());
    assert_eq!(freed.color, Color::new(1.0, 0.0, 254.0 / 255.0));
    // The variant's colour map at its tile, and its detail's on top.
    let moss = &terrain.materials[23];
    assert_eq!(moss.side.as_ref().unwrap().name.as_ref(), "rbxassetid://1");
    assert_eq!(moss.side.as_ref().unwrap().studs, 8.0);
    assert_eq!(moss.top.as_ref().unwrap().name.as_ref(), "rbxassetid://2");
    assert_eq!(moss.top.as_ref().unwrap().studs, 10.0);
    assert!(moss.bottom.is_none());
    // Grass, overridden.
    assert_eq!(side(&terrain, 0), "rbxassetid://3");
    // Rock, not overridden: its own name names no variant.
    assert_eq!(side(&terrain, 6), image_id("Rock"));
}
