//! What covers a part and what shape it is drawn as, read from small trees.

use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{AlphaMode, Block, Color, Face, Fidelity, Fit, Lay, Shade, Shape};
use placewright_scene::blocks;

struct Tree {
    model: DataModel,
    workspace: InstanceId,
}

impl Tree {
    fn new() -> Tree {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        Tree { model, workspace }
    }

    fn add(&mut self, class: &str, parent: InstanceId) -> InstanceId {
        let id = self.model.create(class).unwrap();
        self.model.set_parent(id, Some(parent)).unwrap();
        id
    }

    fn part(&mut self, class: &str, size: [f32; 3]) -> InstanceId {
        let id = self.add(class, self.workspace);
        self.set(id, "Size", Value::Vector3(size));
        id
    }

    fn set(&mut self, id: InstanceId, name: &str, value: Value) {
        self.model.set_unchecked(id, name, value).unwrap();
    }

    fn number(&mut self, id: InstanceId, name: &str, value: f64) {
        self.set(id, name, Value::Number(value));
    }

    /// Sets an enum property to an item by its name.
    fn item(&mut self, id: InstanceId, property: &str, of: &str, name: &str) {
        let number = self.model.class_db().enum_item(of, name).unwrap().value;
        self.set(id, property, Value::enum_item(of, number));
    }

    fn content(&mut self, id: InstanceId, name: &str, uri: &str) {
        self.set(id, name, Value::Content(Some(uri.into())));
    }

    fn blocks(&self) -> Vec<Block> {
        blocks(&self.model)
    }
}

fn mesh(block: &Block) -> &str {
    block.model.as_ref().map_or("", |model| &model.mesh)
}

#[test]
fn every_member_of_a_decal_is_read_and_they_lie_in_their_order() {
    let mut tree = Tree::new();
    let part = tree.part("Part", [4.0; 3]);
    let decal = tree.add("Decal", part);
    tree.content(decal, "TextureContent", "rbxassetid://1");
    tree.item(decal, "Face", "NormalId", "Top");
    tree.number(decal, "Rotation", 90.0);
    tree.set(decal, "UVScale", Value::Vector2([2.0, 3.0]));
    tree.set(decal, "UVOffset", Value::Vector2([0.25, 0.5]));
    tree.set(decal, "ZIndex", Value::Int(4));
    tree.number(decal, "LocalTransparencyModifier", 0.5);
    let blocks = tree.blocks();
    let surface = &blocks[0].surfaces[0];
    assert_eq!((surface.face, surface.order), (Face::Top, 4));
    assert_eq!(surface.placing.turn, 90.0);
    assert_eq!(surface.placing.scale, [2.0, 3.0]);
    assert_eq!(surface.placing.offset, [0.25, 0.5]);
    assert_eq!(surface.transparency, 0.5);
    // Nothing in it needs more than a block shows.
    assert!(blocks[0].model.is_none());

    // One with a map of how it takes the light does, and so does one of hard pixels.
    tree.content(decal, "NormalMapContent", "rbxassetid://2");
    let blocks = tree.blocks();
    assert_eq!(mesh(&blocks[0]), "made:block");
    let maps = blocks[0].surfaces[0].maps.as_ref().unwrap();
    assert_eq!(maps.normal.as_deref(), Some("rbxassetid://2"));
    tree.set(decal, "NormalMapContent", Value::Content(None));
    tree.item(decal, "ResampleMode", "ResamplerMode", "Pixelated");
    let blocks = tree.blocks();
    assert!(blocks[0].surfaces[0].pixelated && blocks[0].model.is_some());
}

#[test]
fn a_mesh_part_keeps_its_decals() {
    let mut tree = Tree::new();
    let part = tree.part("MeshPart", [4.0; 3]);
    tree.content(part, "MeshContent", "rbxassetid://9");
    let decal = tree.add("Decal", part);
    tree.content(decal, "TextureContent", "rbxassetid://1");
    let block = &tree.blocks()[0];
    assert_eq!(mesh(block), "rbxassetid://9");
    assert_eq!(block.surfaces.len(), 1);
}

#[test]
fn a_part_is_covered_by_its_variant_and_failing_that_by_its_materials() {
    let mut tree = Tree::new();
    let service = tree.model.create_service("MaterialService").unwrap();
    for (name, image) in [("Tiles", "rbxassetid://5"), ("Moss", "rbxassetid://6")] {
        let variant = tree.add("MaterialVariant", service);
        tree.set(variant, "Name", Value::string(name));
        tree.item(variant, "BaseMaterial", "Material", "Brick");
        tree.content(variant, "ColorMapContent", image);
        tree.number(variant, "StudsPerTile", 3.0);
        if name == "Moss" {
            tree.item(variant, "MaterialPattern", "MaterialPattern", "Organic");
        }
    }
    let part = tree.part("Part", [4.0; 3]);
    let covers = |tree: &Tree| {
        let blocks = tree.blocks();
        let skin = blocks[0].model.as_ref()?.skin.clone()?;
        Some((skin.color?.to_string(), skin.lay))
    };
    tree.set(part, "MaterialVariant", Value::string("Tiles"));
    assert_eq!(covers(&tree), None, "it is a variant of brick");
    tree.item(part, "Material", "Material", "Brick");
    let tiled = |organic| Lay::Tiled {
        studs: 3.0,
        organic,
    };
    let tiles = ("rbxassetid://5".to_owned(), tiled(false));
    assert_eq!(covers(&tree), Some(tiles));
    tree.set(part, "MaterialVariant", Value::string(""));
    assert_eq!(covers(&tree), None);
    tree.set(service, "BrickName", Value::string("Moss"));
    let moss = ("rbxassetid://6".to_owned(), tiled(true));
    assert_eq!(covers(&tree), Some(moss));
}

#[test]
fn a_surface_appearance_is_read_whole() {
    let mut tree = Tree::new();
    let part = tree.part("MeshPart", [4.0; 3]);
    tree.content(part, "MeshContent", "rbxassetid://9");
    let over = tree.add("SurfaceAppearance", part);
    for (name, uri) in [
        ("ColorMapContent", "c"),
        ("NormalMapContent", "n"),
        ("RoughnessMapContent", "r"),
        ("MetalnessMapContent", "m"),
        ("EmissiveMaskContent", "e"),
    ] {
        tree.content(over, name, uri);
    }
    tree.item(over, "AlphaMode", "AlphaMode", "Transparency");
    tree.set(over, "Color", Value::Color3([0.5, 1.0, 1.0]));
    tree.set(over, "EmissiveTint", Value::Color3([1.0, 0.5, 0.0]));
    tree.number(over, "EmissiveStrength", 2.0);
    let blocks = tree.blocks();
    let skin = blocks[0].model.as_ref().unwrap().skin.as_ref().unwrap();
    assert_eq!(blocks[0].model.as_ref().unwrap().shade, Shade::None);
    assert_eq!(skin.alpha, AlphaMode::Transparency);
    assert_eq!(skin.tint, Color::new(0.5, 1.0, 1.0));
    assert_eq!(skin.maps.light, [2.0, 1.0, 0.0]);
    assert_eq!(skin.maps.glow.as_deref(), Some("e"));
    assert_eq!(skin.maps(0.0).into_iter().flatten().count(), 5);
}

#[test]
fn a_truss_is_drawn_as_one_of_its_style_and_shows_no_images() {
    let mut tree = Tree::new();
    let part = tree.part("TrussPart", [2.0, 12.0, 2.0]);
    let decal = tree.add("Decal", part);
    tree.content(decal, "TextureContent", "rbxassetid://1");
    let blocks = tree.blocks();
    assert!(mesh(&blocks[0]).starts_with("made:truss:"));
    assert_eq!(blocks[0].surfaces, []);
    tree.item(part, "Style", "Style", "NoSupports");
    assert_ne!(mesh(&tree.blocks()[0]), mesh(&blocks[0]));
}

#[test]
fn hinges_and_motors_show_what_turns_on_them() {
    let mut tree = Tree::new();
    let part = tree.part("Part", [4.0, 2.0, 2.0]);
    tree.item(part, "RightSurface", "SurfaceType", "Hinge");
    tree.item(part, "TopSurface", "SurfaceType", "Motor");
    let blocks = tree.blocks();
    assert_eq!(blocks.len(), 1 + 1 + 2);
    let pin = &blocks[1];
    assert_eq!(pin.shape, Shape::Cylinder);
    // It stands on the middle of the face, its axis out of it.
    assert_eq!(pin.transform.position[1..], [0.0, 0.0]);
    let foot = pin.transform.position[0] - pin.size[0] / 2.0;
    assert!((foot - 2.0).abs() < 1e-5, "{foot}");
}

#[test]
fn each_older_mesh_gives_a_part_its_shape_and_size() {
    let mut tree = Tree::new();
    let part = tree.part("Part", [2.0, 4.0, 3.0]);
    let older = tree.add("SpecialMesh", part);
    tree.set(older, "Scale", Value::Vector3([1.0, 0.5, 1.0]));
    for (kind, shape, made) in [
        ("Sphere", Shape::Ball, ""),
        ("Cylinder", Shape::Cylinder, ""),
        ("Wedge", Shape::Wedge, ""),
        ("Brick", Shape::Block, ""),
        ("Prism", Shape::Block, "made:prism"),
        ("Pyramid", Shape::Block, "made:pyramid"),
        ("ParallelRamp", Shape::Block, "made:parallel-ramp"),
        ("RightAngleRamp", Shape::Block, "made:wedge"),
        ("CornerWedge", Shape::CornerWedge, ""),
    ] {
        tree.item(older, "MeshType", "MeshType", kind);
        let block = &tree.blocks()[0];
        assert_eq!((block.shape, mesh(block)), (shape, made), "{kind}");
        assert_eq!(block.size, [2.0, 2.0, 3.0], "{kind}");
    }
    tree.model.destroy(older).unwrap();
    // Upright, as wide as the narrower side of the part, and pushed up by its offset.
    let upright = tree.add("CylinderMesh", part);
    tree.set(upright, "Offset", Value::Vector3([0.0, 1.0, 0.0]));
    let block = &tree.blocks()[0];
    assert_eq!(
        (block.shape, block.size),
        (Shape::Cylinder, [4.0, 2.0, 2.0])
    );
    assert_eq!(block.transform.position, [0.0, 1.0, 0.0]);
    let long = block.transform.direction_to_world([1.0, 0.0, 0.0]);
    assert!((long[1].abs() - 1.0).abs() < 1e-6, "{long:?}");
}

#[test]
fn a_union_shows_the_colours_of_its_parts_or_its_own() {
    let mut tree = Tree::new();
    let part = tree.part("UnionOperation", [4.0; 3]);
    tree.set(part, "CFrame", Value::CFrame(CFrame::IDENTITY));
    tree.set(part, "Color", Value::Color3([1.0, 0.0, 0.0]));
    // With no mesh made of it, it is its box.
    assert_eq!(mesh(&tree.blocks()[0]), "");
    tree.content(part, "Content", "placewright://unions/a");
    let block = &tree.blocks()[0];
    let model = block.model.as_ref().unwrap();
    assert_eq!(&*model.mesh, "placewright://unions/a");
    assert_eq!((model.fit, model.shade), (Fit::Fill, Shade::Paint));
    assert_eq!(block.color, Color::WHITE);
    tree.set(part, "UsePartColor", Value::Bool(true));
    tree.number(part, "SmoothingAngle", 30.0);
    let block = &tree.blocks()[0];
    let model = block.model.as_ref().unwrap();
    assert_eq!(&*model.mesh, "placewright://unions/a#smooth=30");
    assert_eq!(model.shade, Shade::None);
    assert_eq!(block.color, Color::new(1.0, 0.0, 0.0));
}

#[test]
fn how_finely_a_mesh_is_drawn_is_as_its_part_asks() {
    let mut tree = Tree::new();
    let part = tree.part("MeshPart", [4.0; 3]);
    tree.content(part, "MeshContent", "rbxassetid://9");
    let fidelity = |tree: &Tree| tree.blocks()[0].model.as_ref().unwrap().fidelity;
    assert_eq!(fidelity(&tree), Fidelity::Automatic);
    for (item, wanted) in [
        ("Precise", Fidelity::Precise),
        ("Performance", Fidelity::Performance),
        ("Automatic", Fidelity::Automatic),
    ] {
        tree.item(part, "RenderFidelity", "RenderFidelity", item);
        assert_eq!(fidelity(&tree), wanted, "{item}");
    }
}

#[test]
fn what_solid_modelling_made_off_its_part_is_drawn_and_measured_there() {
    let mut tree = Tree::new();
    let part = tree.part("UnionOperation", [4.0, 2.0, 2.0]);
    tree.content(part, "Content", "placewright://made/a@0.5,0,-1");
    let block = &tree.blocks()[0];
    assert_eq!(mesh(block), "placewright://made/a");
    assert_eq!(block.transform.position, [2.0, 0.0, -2.0]);
    let model = tree.add("Model", tree.workspace);
    tree.model.set_parent(part, Some(model)).unwrap();
    let (middle, size) = placewright_core::model::bounding_box(&tree.model, model);
    assert_eq!((middle.position, size), ([2.0, 0.0, -2.0], [4.0, 2.0, 2.0]));
}

#[test]
fn a_part_of_a_mesh_a_script_edits_keeps_the_scale_it_was_made_at() {
    use placewright_core::made::{edited, Made};
    let mut tree = Tree::new();
    let made = Made::of(&tree.model);
    let live = made.name_edited(tree.workspace);
    let name = made.keep_edited(&live, [1].into(), [2.0, 4.0, 1.0], [1.0, 0.0, 0.0]);
    let part = tree.part("MeshPart", [4.0; 3]);
    tree.content(part, "MeshContent", &name);
    let block = &tree.blocks()[0];
    let model = block.model.as_ref().unwrap();
    assert_eq!((&model.mesh, model.fit), (&live, Fit::Times));
    assert_eq!(edited(&name).unwrap().live, &*live);
    assert_eq!(block.size, [2.0, 1.0, 4.0]);
    assert_eq!(block.transform.position, [-2.0, 0.0, 0.0]);
}

#[test]
fn a_head_is_drawn_with_its_face_controls() {
    let mut tree = Tree::new();
    let head = tree.part("MeshPart", [2.0; 3]);
    tree.content(head, "MeshContent", "rbxassetid://1");
    let face = tree.add("FaceControls", head);
    let shown = |tree: &Tree| tree.blocks()[0].model.as_ref().unwrap().face.clone();
    assert_eq!(shown(&tree), []);
    for (name, share) in [("JawDrop", 0.5), ("LeftEyeClosed", 3.0)] {
        tree.model.set(face, name, Value::Number(share)).unwrap();
    }
    assert_eq!(shown(&tree), [(25, 0.5), (43, 1.0)]);
}
