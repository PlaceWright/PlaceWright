//! The terrain, read from trees built by hand and from the terrain place.

#![allow(clippy::disallowed_methods)] // A test reads its fixture from disk.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Color, Grass, Water, DEFAULT_TERRAIN_COLORS};
use placewright_scene::terrain::{image_id, CHUNKS_PER_READ};
use placewright_scene::TerrainCache;
use placewright_terrain::far::{gist, message};
use placewright_terrain::{Grid, Live, Material, Mesher, Voxel};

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
        .and_then(|image| image.name.as_ref())
        .map_or(String::new(), |name| name.to_string())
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
    let faces = |i: usize| {
        terrain.materials[i]
            .faces()
            .map(|image| image.unwrap().name.as_ref().unwrap().to_string())
    };
    // Soil shows on grass's steep faces and under it, and moss on pavement's sides
    // alone; mud is the same all round.
    let id = |name: &str| format!("placewright://terrain/{name}");
    assert_eq!(faces(0), ["grass-side", "grass", "grass-side"].map(id));
    assert_eq!(
        faces(17),
        ["grass-side", "leafygrass", "grass-side"].map(id)
    );
    assert_eq!(faces(20), ["pavement-side", "pavement", "pavement"].map(id));
    assert_eq!(faces(10), ["mud"; 3].map(id));
    let soil = terrain.materials[0].side.as_ref().unwrap();
    let map = |map: &Option<Rc<str>>| map.as_deref().unwrap().to_owned();
    assert_eq!(map(&soil.normal), id("grass-side-normal"));
    assert_eq!(map(&soil.roughness), id("grass-side-roughness"));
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
fn the_grass_is_read_and_drawn_only_with_decoration_on() {
    let (mut model, id) = model(grid(1));
    // `Decoration` is off for a terrain that does not state it, as the class has it;
    // a place saved by Studio states it on.
    let mut cache = TerrainCache::new();
    assert_eq!(cache.read(&model).unwrap().grass, None);
    model.set(id, "Decoration", Value::Bool(true)).unwrap();
    assert_eq!(cache.read(&model).unwrap().grass, Some(Grass::default()));
    model.set(id, "GrassLength", Value::Number(0.3)).unwrap();
    let workspace = model.service("Workspace").unwrap();
    model
        .set(workspace, "GlobalWind", Value::Vector3([10.0, 0.0, -4.0]))
        .unwrap();
    assert_eq!(
        cache.read(&model).unwrap().grass,
        Some(Grass {
            length: 0.3,
            wind: [10.0, 0.0, -4.0],
        })
    );
    // The length is held to its range.
    model.set(id, "GrassLength", Value::Number(5.0)).unwrap();
    assert_eq!(cache.read(&model).unwrap().grass.unwrap().length, 1.0);
    // With `Decoration` off there is none, and turned on again it comes back.
    model.set(id, "Decoration", Value::Bool(false)).unwrap();
    assert_eq!(cache.read(&model).unwrap().grass, None);
    model.set(id, "Decoration", Value::Bool(true)).unwrap();
    assert!(cache.read(&model).unwrap().grass.is_some());
}

#[test]
fn the_terrain_place_is_grass_brick_and_ice_with_a_pond() {
    let model = placewright_testkit::places::load(placewright_testkit::places::TERRAIN);
    let terrain = TerrainCache::new().read(&model).unwrap();
    let used = terrain.mesh.used_materials();
    let names: Vec<_> = (0..21)
        .filter(|&i| used[i])
        .map(|i| side(&terrain, i))
        .collect();
    assert_eq!(names, ["grass-side", "Brick", "ice-side"].map(image_id));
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
    // Its grass is the default, with no wind.
    assert_eq!(terrain.grass, Some(Grass::default()));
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
    let (mut model, id) = model(floor(3));
    // In the middle of the floor, near enough every chunk to see it in full detail.
    look_from(&mut model, [192.0, 20.0, 192.0]);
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

    // Those far enough to have less detail are made from voxels further out, so the
    // chunks touching the layer wait too.
    let before = cache.meshed();
    let mut batches: Vec<Vec<[i32; 3]>> = Vec::new();
    loop {
        let meshed = cache.meshed();
        let terrain = cache.read(&model).unwrap();
        assert!(cache.meshed() - meshed <= CHUNKS_PER_READ as u64);
        batches.push(terrain.mesh.changed_since(revision).unwrap().collect());
        revision = terrain.mesh.revision();
        if cache.waiting() == 0 {
            break;
        }
        assert_eq!(cache.meshed() - meshed, CHUNKS_PER_READ as u64);
    }
    let waited = (cache.meshed() - before) as usize;
    assert!(waited > changed.len(), "{waited}");
    assert_eq!(batches.len(), waited.div_ceil(CHUNKS_PER_READ));
    // Every chunk the layer changed is meshed again, and none meshed in a read is
    // nearer than any meshed in the one before.
    assert!(changed
        .iter()
        .all(|at| batches.iter().any(|b| b.contains(at))));
    for pair in batches.windows(2) {
        let farthest = pair[0].iter().map(away).fold(0.0, f32::max);
        assert!(pair[1].iter().all(|at| away(at) >= farthest));
    }
    // Once drained, a read meshes nothing.
    let meshed = cache.meshed();
    cache.read(&model).unwrap();
    assert_eq!(cache.meshed(), meshed);
}

#[test]
fn a_read_with_a_budget_meshes_a_new_terrain_a_few_chunks_at_a_time_nearest_first() {
    let side = 6;
    let (mut model, _) = model(floor(side));
    let eye = [100.0, 20.0, 600.0];
    look_from(&mut model, eye);
    let whole = TerrainCache::new().read(&model).unwrap();
    let away = |at: &[i32; 3]| -> f32 {
        (0..3)
            .map(|a| ((at[a] as f32 + 0.5) * 128.0 - eye[a]).powi(2))
            .sum()
    };

    // A budget of nothing meshes nothing, and counts every chunk the terrain may
    // have a mesh in as waiting.
    let mut cache = TerrainCache::new();
    assert!(cache.read_within(&model, &mut || false).is_none());
    assert_eq!(cache.meshed(), 0);
    assert!(cache.waiting() >= whole.mesh.len());

    // A budget of a few chunks a read meshes that many, nearest the camera first.
    const SHARE: u64 = 5;
    let mut batches: Vec<Vec<[i32; 3]>> = Vec::new();
    let mut revision = 0;
    while cache.waiting() > 0 {
        let before = cache.meshed();
        let mut asked = 0;
        let terrain = cache
            .read_within(&model, &mut || {
                asked += 1;
                asked <= SHARE
            })
            .unwrap();
        let meshed = cache.meshed() - before;
        assert!(meshed == SHARE || cache.waiting() == 0, "{meshed}");
        batches.push(terrain.mesh.changed_since(revision).unwrap().collect());
        revision = terrain.mesh.revision();
        assert!(batches.len() < 100);
    }
    assert!(batches.len() > 2, "{}", batches.len());
    for pair in batches.windows(2) {
        let farthest = pair[0].iter().map(away).fold(0.0, f32::max);
        assert!(pair[1].iter().all(|at| away(at) >= farthest));
    }
    // And it ends with the mesh a whole read makes.
    let spread = cache.read_within(&model, &mut || true).unwrap();
    assert_eq!(spread.mesh.len(), whole.mesh.len());
    for (at, chunk) in whole.mesh.chunks() {
        assert!(spread.mesh.chunk(at).is_some_and(|spread| spread == chunk));
    }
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
    assert_eq!(
        moss.side.as_ref().unwrap().name.as_deref().unwrap(),
        "rbxassetid://1"
    );
    assert_eq!(moss.side.as_ref().unwrap().studs, 8.0);
    assert_eq!(
        moss.top.as_ref().unwrap().name.as_deref().unwrap(),
        "rbxassetid://2"
    );
    assert_eq!(moss.top.as_ref().unwrap().studs, 10.0);
    assert!(moss.bottom.is_none());
    // Grass, overridden: on every face, its own soil gone.
    assert_eq!(side(&terrain, 0), "rbxassetid://3");
    assert!(terrain.materials[0].top.is_none() && terrain.materials[0].bottom.is_none());
    // Rock, not overridden: its own name names no variant.
    assert_eq!(side(&terrain, 6), image_id("Rock"));
}

#[test]
fn every_map_of_a_variant_and_of_its_details_is_read_by_face() {
    use placewright_render::TerrainTiling;
    let (mut model, _) = model(grid(1));
    let service = model.create_service("MaterialService").unwrap();
    let lush = instance(&mut model, "MaterialVariant", "Lush", service);
    let grass = enum_value(&model, "Material", "Grass");
    model.set(lush, "BaseMaterial", grass).unwrap();
    model
        .set_unchecked(service, "GrassName", Value::string("Lush"))
        .unwrap();
    // With no image at all, the variant leaves the material as it was.
    let before = TerrainCache::new().read(&model).unwrap().materials[0].clone();
    assert_eq!(
        before.faces()[1].unwrap().name.as_deref(),
        Some(image_id("Grass")).as_deref()
    );

    let fill = |model: &mut DataModel, id: InstanceId, maps: &[&str], of: &str| {
        for map in maps {
            let name = Value::Content(Some(format!("rbxassetid://{of}{map}").as_str().into()));
            model.set(id, &format!("{map}Content"), name).unwrap();
        }
    };
    const MAPS: [&str; 5] = [
        "ColorMap",
        "NormalMap",
        "RoughnessMap",
        "MetalnessMap",
        "EmissiveMask",
    ];
    fill(&mut model, lush, &MAPS, "all");
    let organic = enum_value(&model, "MaterialPattern", "Organic");
    model.set(lush, "MaterialPattern", organic).unwrap();
    model
        .set(lush, "EmissiveStrength", Value::Number(3.0))
        .unwrap();
    model
        .set(lush, "EmissiveTint", Value::Color3([1.0, 0.5, 0.0]))
        .unwrap();
    // The bottom has a normal map of its own and nothing else.
    let under = instance(&mut model, "TerrainDetail", "Under", lush);
    let face = enum_value(&model, "TerrainFace", "Bottom");
    model.set(under, "Face", face).unwrap();
    fill(&mut model, under, &MAPS[1..2], "under");

    let terrain = TerrainCache::new().read(&model).unwrap();
    let material = &terrain.materials[0];
    let [side, top, bottom] = material.faces().map(Option::unwrap);
    assert_eq!(side, top);
    let named = |name: &Option<Rc<str>>| name.as_deref().map(str::to_owned);
    let all = |map: &str| Some(format!("rbxassetid://all{map}"));
    assert_eq!(named(&side.name), all("ColorMap"));
    assert_eq!(named(&side.normal), all("NormalMap"));
    assert_eq!(named(&side.roughness), all("RoughnessMap"));
    assert_eq!(named(&side.metalness), all("MetalnessMap"));
    assert_eq!(named(&side.glow), all("EmissiveMask"));
    assert_eq!(side.light, [3.0, 1.5, 0.0]);
    assert_eq!(side.tiling, TerrainTiling::Organic);
    assert_eq!(
        named(&bottom.normal),
        Some("rbxassetid://underNormalMap".into())
    );
    assert!(bottom.name.is_none() && bottom.roughness.is_none() && bottom.glow.is_none());
    assert_eq!(bottom.tiling, TerrainTiling::Regular);
    // All of them are asked for.
    assert_eq!(material.images().count(), 6);
}

#[test]
fn far_chunks_are_meshed_once_with_less_detail() {
    use placewright_scene::terrain::detail_level;
    let coarse = placewright_render::Detail::FULL.coarse_terrain;
    let side = 16;
    let (mut model, id) = model(floor(side));
    look_from(&mut model, [0.0, 20.0, 0.0]);
    let mut cache = TerrainCache::new();
    let terrain = cache.read(&model).unwrap();
    // Each chunk is meshed once, at the detail its distance asks for.
    let chunks = live(&model, id)
        .borrow()
        .grid()
        .meshes_changed_since(0)
        .count();
    assert_eq!(cache.meshed(), chunks as u64);
    assert_eq!(cache.waiting(), 0);
    assert_eq!(cache.level([0, 0, 0]), Some(0));
    assert_eq!(cache.level([4, 0, 0]), Some(1));
    assert_eq!(cache.level([8, 0, 0]), Some(2));
    assert_eq!(cache.level([15, 0, 15]), Some(3));
    let far = terrain.mesh.chunk([15, 0, 15]).unwrap();
    assert_eq!(far.level, 3);
    let full = placewright_terrain::mesh_chunk(live(&model, id).borrow().grid(), [15, 0, 15]);
    assert!(far.solid.triangles() * 16 < full.solid.triangles());
    // A chunk at a boundary keeps the detail it has until it is well past it.
    let at = coarse[0];
    let detail_level = |distance, now| detail_level(distance, now, coarse);
    assert_eq!(detail_level(at - 10.0, None), 0);
    assert_eq!(detail_level(at + 10.0, None), 1);
    assert_eq!(detail_level(at + 10.0, Some(0)), 0);
    assert_eq!(detail_level(at - 10.0, Some(1)), 1);
    assert_eq!(detail_level(at + 40.0, Some(0)), 1);
    assert_eq!(detail_level(at - 40.0, Some(1)), 0);
    // From far off, a level jumps as far as it must.
    assert_eq!(detail_level(5000.0, Some(0)), 3);
}

/// A client that holds a few chunks of a floor draws the rest from their gists, with
/// the least detail, until it is sent them.
#[test]
fn chunks_not_held_are_drawn_from_their_gists() {
    let whole = Grid::decode(&floor(6)).unwrap();
    let held = [[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1]];
    let (mut model, id) = model(whole.encode_chunks(held));
    look_from(&mut model, [100.0, 20.0, 100.0]);
    let mut cache = TerrainCache::new();
    let near = cache.read(&model).unwrap();
    assert!(near.mesh.chunk([4, 0, 4]).is_none());
    drop(near);

    let gists: Vec<Vec<u8>> = whole.chunks().map(|(at, _)| gist(&whole, at)).collect();
    let bytes = message(true, gists.iter().map(Vec::as_slice));
    live(&model, id)
        .borrow_mut()
        .far_mut()
        .apply(&bytes)
        .unwrap();
    let settle = |cache: &mut TerrainCache| loop {
        let terrain = cache.read(&model).unwrap();
        if cache.waiting() == 0 {
            return terrain;
        }
    };
    let all = settle(&mut cache);
    assert_eq!(cache.level([1, 0, 1]), Some(0));
    assert_eq!(cache.level([4, 0, 4]), Some(3));
    // Its top is where the whole floor's is from afar.
    let top = |terrain: &placewright_render::Terrain, at: [i32; 3]| {
        let solid = &terrain.mesh.chunk(at).unwrap().solid;
        solid
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::MIN, f32::max)
    };
    let afar = Mesher::new().mesh_coarse(&whole, [4, 0, 4], 3).solid;
    let afar = afar.positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
    assert!((top(&all, [4, 0, 4]) - afar).abs() < 0.1);
    drop(all);
    // Nothing else sees it: the voxels held are what they were.
    assert_eq!(live(&model, id).borrow().grid().chunk_count(), held.len());

    // Sent the chunk, it is drawn from its voxels, by its distance.
    let chunk = whole.encode_chunks([[2, 0, 1]]);
    live(&model, id)
        .borrow_mut()
        .grid_mut()
        .apply(&chunk)
        .unwrap();
    drop(settle(&mut cache));
    assert_eq!(cache.level([2, 0, 1]), Some(0));

    // With the gists let go, only what is held is drawn.
    live(&model, id)
        .borrow_mut()
        .far_mut()
        .apply(&message(true, []))
        .unwrap();
    let left = settle(&mut cache);
    assert!(left.mesh.chunk([4, 0, 4]).is_none());
    assert!(left.mesh.chunk([1, 0, 1]).is_some());
}

#[test]
fn less_detail_meshes_far_chunks_again_a_few_a_read() {
    use placewright_render::Level;
    let (mut model, _) = model(floor(16));
    look_from(&mut model, [0.0, 20.0, 0.0]);
    let mut cache = TerrainCache::new();
    cache.read(&model).unwrap();
    let level = |cache: &TerrainCache| cache.level([2, 0, 0]);
    assert_eq!(level(&cache), Some(0));
    let made = cache.meshed();
    // The same detail changes nothing.
    cache.set_detail(&Level::HIGHEST.detail());
    cache.read(&model).unwrap();
    assert_eq!(cache.meshed(), made);
    // Less is made under the same budget as any other change.
    cache.set_detail(&Level::LOWEST.detail());
    cache.read(&model).unwrap();
    assert!(cache.waiting() > 0);
    assert!(cache.meshed() - made <= CHUNKS_PER_READ as u64);
    while cache.waiting() > 0 {
        cache.read(&model).unwrap();
    }
    assert_eq!(level(&cache), Some(1));
    // And all of it again once asked for.
    cache.set_detail(&Level::HIGHEST.detail());
    cache.read(&model).unwrap();
    while cache.waiting() > 0 {
        cache.read(&model).unwrap();
    }
    assert_eq!(level(&cache), Some(0));
}

#[test]
fn a_moving_camera_meshes_again_the_chunks_whose_detail_changes() {
    let side = 8;
    let (mut model, _) = model(floor(side));
    look_from(&mut model, [0.0, 20.0, 0.0]);
    let mut cache = TerrainCache::new();
    cache.read(&model).unwrap();
    assert_eq!(cache.level([7, 0, 7]), Some(2));
    let meshed = cache.meshed();
    // To the far corner: the chunks there come to full detail, those left behind go
    // to less, a few each read, and each chunk is drawn all the while.
    let camera = model
        .get(model.service("Workspace").unwrap(), "CurrentCamera")
        .unwrap();
    let Value::Instance(Some(camera)) = camera else {
        panic!()
    };
    let set = |model: &mut DataModel, at: [f32; 3]| {
        model
            .set(camera, "CFrame", Value::CFrame(CFrame::from_position(at)))
            .unwrap();
    };
    set(&mut model, [1000.0, 20.0, 1000.0]);
    cache.read(&model).unwrap();
    assert!(cache.waiting() > 0);
    while cache.waiting() > 0 {
        let terrain = cache.read(&model).unwrap();
        for x in 0..side {
            for z in 0..side {
                assert!(terrain.mesh.chunk([x, 0, z]).is_some());
            }
        }
    }
    assert_eq!(cache.level([7, 0, 7]), Some(0));
    assert_eq!(cache.level([0, 0, 0]), Some(2));
    let moved = cache.meshed();
    assert!(moved > meshed);
    // Back and forth across a boundary, by less than the margin: nothing changes.
    // Chunk [3, 0, 4] is 384 studs off at x = 896, at the first boundary.
    for x in [896.0, 886.0, 906.0, 890.0] {
        set(&mut model, [x, 0.0, 512.0]);
        while cache.read(&model).is_some() && cache.waiting() > 0 {}
    }
    let settled = cache.meshed();
    for x in [893.0, 903.0, 893.0, 903.0] {
        set(&mut model, [x, 0.0, 512.0]);
        cache.read(&model).unwrap();
    }
    assert_eq!(cache.meshed(), settled);
}

#[test]
fn a_write_meshes_again_the_chunks_with_less_detail_round_it() {
    let (mut model, id) = model(floor(8));
    look_from(&mut model, [0.0, 20.0, 0.0]);
    let mut cache = TerrainCache::new();
    cache.read(&model).unwrap();
    let stone = Voxel::full(Material(8));
    // In the middle of a near chunk: that chunk alone.
    let before = cache.meshed();
    live(&model, id)
        .borrow_mut()
        .grid_mut()
        .set([16, 4, 16], stone);
    cache.read(&model).unwrap();
    assert_eq!(cache.meshed() - before, 1);
    // In the middle of a far one: it and the chunks touching it with less detail, as
    // their meshes are made from voxels that far out.
    assert_eq!(cache.level([3, 0, 3]), Some(1));
    let before = cache.meshed();
    live(&model, id)
        .borrow_mut()
        .grid_mut()
        .set([3 * 32 + 16, 4, 3 * 32 + 16], stone);
    while {
        cache.read(&model).unwrap();
        cache.waiting() > 0
    } {}
    let again = cache.meshed() - before;
    assert!(again > 9 && again <= 27, "{again}");
}

/// The materials place: a slot for each way a variant may be made, and two overrides.
#[test]
fn the_materials_place_reads_every_variant_and_has_every_image() {
    use placewright_testkit::places;
    let model = places::load("14-materials/Materials.rbxlx");
    let terrain = TerrainCache::new().read(&model).unwrap();
    let used = terrain.mesh.used_materials();
    let drawn: Vec<usize> = (0..used.len()).filter(|&i| used[i]).collect();
    // Grass and sand, overridden, and the place's own slots 23 to 28.
    assert_eq!(drawn, [0, 4, 21, 22, 23, 24, 25, 26]);
    let of = |i: usize| terrain.materials[i].side.as_ref().unwrap();
    let id = |n: u32| Some(format!("rbxassetid://9001400000000{n:02}"));
    let name = |name: &Option<Rc<str>>| name.as_deref().map(str::to_owned);
    assert_eq!(name(&of(21).roughness), id(3));
    assert_eq!(name(&of(23).metalness), id(9));
    assert_eq!(name(&of(24).glow), id(11));
    let [side, top, bottom] = terrain.materials[25].faces();
    let faces = [side, top, bottom].map(|face| name(&face.unwrap().name));
    assert_eq!(faces, [id(12), id(13), id(14)]);
    assert!(of(26).name.is_none() && of(26).normal.is_some());
    assert_eq!(name(&of(4).name), id(17));
    assert_eq!(name(&of(0).name), id(16));
    for i in drawn {
        for image in terrain.materials[i].images() {
            let file = image.trim_start_matches("rbxassetid://");
            let file = places::path(&format!("14-materials/assets/{file}.png"));
            assert!(file.is_file(), "{}", file.display());
        }
    }
    // What Studio keeps for its own physics is kept as it was, though nothing reads it.
    let kept = model.get(places::terrain(&model), "PhysicsGrid").unwrap();
    assert!(matches!(kept, Value::Bytes(bytes) if bytes[..2] == [2, 3]));
}
