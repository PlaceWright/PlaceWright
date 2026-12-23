//! Blocks and the camera, read from small trees built by hand.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{AlphaMode, Color, Face, Finish, Fit, Material, Shape, Tiling, Transform};
use placewright_scene::{
    blocks, camera, death_vignette, face_of, finish_named, lighting, sun_direction,
    FORCE_FIELD_SIZE,
};

fn model() -> (DataModel, InstanceId) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    (model, workspace)
}

fn child(model: &mut DataModel, class: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn face(model: &DataModel, name: &str) -> Value {
    let item = model.class_db().enum_item("NormalId", name).unwrap();
    Value::enum_item("NormalId", item.value)
}

#[test]
fn faces_have_the_numbers_of_the_enum() {
    let (model, _) = model();
    let number = |name: &str| model.class_db().enum_item("NormalId", name).unwrap().value;
    assert_eq!(face_of(number("Right")), Some(Face::Right));
    assert_eq!(face_of(number("Top")), Some(Face::Top));
    assert_eq!(face_of(number("Back")), Some(Face::Back));
    assert_eq!(face_of(number("Left")), Some(Face::Left));
    assert_eq!(face_of(number("Bottom")), Some(Face::Bottom));
    assert_eq!(face_of(number("Front")), Some(Face::Front));
    assert_eq!(face_of(6), None);
}

#[test]
fn a_part_becomes_a_block() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);
    let turned = CFrame::from_orientation([0.0, 90.0, 0.0]).with_position([1.0, 2.0, 3.0]);
    model.set(part, "CFrame", Value::CFrame(turned)).unwrap();
    model
        .set(part, "Size", Value::Vector3([4.0, 5.0, 6.0]))
        .unwrap();
    model
        .set(part, "Color", Value::Color3([1.0, 0.5, 0.25]))
        .unwrap();
    model.set(part, "Transparency", Value::Number(0.5)).unwrap();

    let blocks = blocks(&model);
    assert_eq!(blocks.len(), 1);
    assert_eq!(
        blocks[0].transform,
        Transform {
            position: [1.0, 2.0, 3.0],
            rotation: turned.rotation
        }
    );
    assert_eq!(blocks[0].size, [4.0, 5.0, 6.0]);
    assert_eq!(blocks[0].color, Color::new(1.0, 0.5, 0.25));
    assert_eq!(blocks[0].transparency, 0.5);
    assert!(blocks[0].surfaces.is_empty());
}

#[test]
fn a_part_left_alone_has_the_defaults_of_its_class() {
    let (mut model, workspace) = model();
    child(&mut model, "Part", workspace);
    let blocks = blocks(&model);
    assert_eq!(blocks[0].transform, Transform::IDENTITY);
    let part = model.children(model.service("Workspace").unwrap()).unwrap()[0];
    assert_eq!(
        model.get(part, "Size").unwrap(),
        Value::Vector3(blocks[0].size)
    );
    assert_eq!(blocks[0].transparency, 0.0);
}

#[test]
fn every_material_a_part_can_have_is_drawn_as_itself() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);
    // An item may have older names too, each with its number.
    let items: BTreeMap<_, _> = model
        .class_db()
        .enum_info("Material")
        .unwrap()
        .items()
        .iter()
        .rev()
        .map(|item| (item.value, item.name.to_string()))
        .collect();
    assert_eq!(items.len(), Material::ALL.len() + 2);
    for (value, name) in items {
        model
            .set(part, "Material", Value::enum_item("Material", value))
            .unwrap();
        let drawn = blocks(&model)[0].material;
        if name == "Air" || name == "Water" {
            assert_eq!(drawn, Material::Plastic, "{name}");
        } else {
            assert_eq!(drawn.name(), name);
        }
    }
}

#[test]
fn a_material_the_enum_does_not_hold_is_plastic() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);
    model
        .set_unchecked(part, "Material", Value::enum_item("Material", 9999))
        .unwrap();
    assert_eq!(blocks(&model)[0].material, Material::Plastic);
}

#[test]
fn surface_types_become_finishes_on_plastic_alone() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);
    let surface = |model: &DataModel, name: &str| {
        let item = model.class_db().enum_item("SurfaceType", name).unwrap();
        Value::enum_item("SurfaceType", item.value)
    };
    for (property, name) in [
        ("RightSurface", "Glue"),
        ("TopSurface", "Studs"),
        ("BackSurface", "Universal"),
        ("LeftSurface", "Hinge"),
        ("BottomSurface", "Inlet"),
        ("FrontSurface", "Weld"),
    ] {
        let value = surface(&model, name);
        model.set(part, property, value).unwrap();
    }
    let finish = blocks(&model)[0].finish;
    assert_eq!(finish[Face::Right.index()], Finish::Grooves);
    assert_eq!(finish[Face::Top.index()], Finish::Studs);
    assert_eq!(finish[Face::Back.index()], Finish::Universal);
    assert_eq!(finish[Face::Left.index()], Finish::Smooth);
    assert_eq!(finish[Face::Bottom.index()], Finish::Inlets);
    assert_eq!(finish[Face::Front.index()], Finish::Grooves);

    let brick = model
        .class_db()
        .enum_item("Material", "Brick")
        .unwrap()
        .value;
    model
        .set(part, "Material", Value::enum_item("Material", brick))
        .unwrap();
    assert_eq!(blocks(&model)[0].finish, [Finish::Smooth; 6]);
}

#[test]
fn every_surface_type_has_a_finish() {
    let (model, _) = model();
    for item in model.class_db().enum_info("SurfaceType").unwrap().items() {
        let expected = match &*item.name {
            "Studs" => Finish::Studs,
            "Inlet" => Finish::Inlets,
            "Universal" => Finish::Universal,
            "Glue" | "Weld" => Finish::Grooves,
            _ => Finish::Smooth,
        };
        assert_eq!(finish_named(&item.name), expected, "{}", item.name);
    }
    assert_eq!(finish_named("NoSuchSurface"), Finish::Smooth);
}

#[test]
fn a_position_set_through_a_view_moves_the_block() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);
    model
        .set(part, "Position", Value::Vector3([0.0, 10.0, 0.0]))
        .unwrap();
    assert_eq!(blocks(&model)[0].transform.position, [0.0, 10.0, 0.0]);
}

#[test]
fn a_local_transparency_modifier_hides_what_the_transparency_lets_through() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);
    let decal = child(&mut model, "Decal", part);
    let content = Value::Content(Some("rbxasset://textures/SpawnLocation.png".into()));
    model.set(decal, "TextureContent", content).unwrap();
    let modifier = |model: &mut DataModel, id, value: f64| {
        model
            .set(id, "LocalTransparencyModifier", Value::Number(value))
            .unwrap();
    };
    model.set(part, "Transparency", Value::Number(0.5)).unwrap();
    modifier(&mut model, part, 0.5);
    modifier(&mut model, decal, 1.0);
    let block = &blocks(&model)[0];
    assert_eq!(block.transparency, 0.75);
    assert_eq!(block.surfaces[0].transparency, 1.0);

    modifier(&mut model, part, 0.0);
    assert_eq!(blocks(&model)[0].transparency, 0.5);
}

#[test]
fn every_kind_of_part_is_found_however_deep_and_nothing_else() {
    let (mut model, workspace) = model();
    let folder = child(&mut model, "Folder", workspace);
    let group = child(&mut model, "Model", folder);
    let spawn = child(&mut model, "SpawnLocation", group);
    let nested = child(&mut model, "Part", spawn);
    child(&mut model, "Camera", workspace);
    // The terrain is a part by class, and is not a block. Scripts cannot create one.
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    // A part outside the workspace is not drawn.
    let storage = model.create_service("ReplicatedStorage").unwrap();
    child(&mut model, "Part", storage);

    model
        .set(spawn, "Size", Value::Vector3([12.0, 1.0, 12.0]))
        .unwrap();
    model
        .set(nested, "Size", Value::Vector3([1.0, 1.0, 1.0]))
        .unwrap();
    let sizes: Vec<_> = blocks(&model).iter().map(|block| block.size).collect();
    assert_eq!(sizes, vec![[12.0, 1.0, 12.0], [1.0, 1.0, 1.0]]);
}

#[test]
fn each_part_type_and_wedge_class_is_drawn_as_its_shape() {
    let (mut model, workspace) = model();
    let shaped = |model: &mut DataModel, class: &str, shape: Option<&str>| {
        let part = child(model, class, workspace);
        model
            .set(part, "Size", Value::Vector3([6.0, 2.0, 4.0]))
            .unwrap();
        model
            .set(part, "TopSurface", {
                let item = model.class_db().enum_item("SurfaceType", "Studs").unwrap();
                Value::enum_item("SurfaceType", item.value)
            })
            .unwrap();
        if let Some(shape) = shape {
            let item = model.class_db().enum_item("PartType", shape).unwrap();
            model
                .set(part, "Shape", Value::enum_item("PartType", item.value))
                .unwrap();
        }
    };
    shaped(&mut model, "Part", None);
    shaped(&mut model, "Part", Some("Ball"));
    shaped(&mut model, "Part", Some("Cylinder"));
    shaped(&mut model, "Part", Some("Wedge"));
    shaped(&mut model, "Part", Some("CornerWedge"));
    shaped(&mut model, "WedgePart", None);
    shaped(&mut model, "CornerWedgePart", None);
    shaped(&mut model, "TrussPart", None);
    let seen: Vec<_> = blocks(&model)
        .iter()
        .map(|block| (block.shape, block.size, block.finish[Face::Top.index()]))
        .collect();
    let (whole, studs, smooth) = ([6.0, 2.0, 4.0], Finish::Studs, Finish::Smooth);
    assert_eq!(
        seen,
        vec![
            (Shape::Block, whole, studs),
            // A ball is as wide as the shortest side, and a cylinder round about X as
            // wide as the shorter of the other two; neither shows a surface type.
            (Shape::Ball, [2.0, 2.0, 2.0], smooth),
            (Shape::Cylinder, [6.0, 2.0, 2.0], smooth),
            (Shape::Wedge, whole, studs),
            (Shape::CornerWedge, whole, studs),
            (Shape::Wedge, whole, studs),
            (Shape::CornerWedge, whole, studs),
            (Shape::Block, whole, studs),
        ]
    );
}

#[test]
fn a_decal_is_stretched_and_a_texture_repeats() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);

    let decal = child(&mut model, "Decal", part);
    model.set(decal, "Texture", Value::string("mark")).unwrap();
    let top = face(&model, "Top");
    model.set(decal, "Face", top).unwrap();

    let texture = child(&mut model, "Texture", part);
    model
        .set(texture, "Texture", Value::string("grid"))
        .unwrap();
    let left = face(&model, "Left");
    model.set(texture, "Face", left).unwrap();
    model
        .set(texture, "StudsPerTileU", Value::Number(8.0))
        .unwrap();
    model
        .set(texture, "StudsPerTileV", Value::Number(4.0))
        .unwrap();
    model
        .set(texture, "OffsetStudsU", Value::Number(1.5))
        .unwrap();
    model
        .set(texture, "Color3", Value::Color3([0.0, 0.0, 0.0]))
        .unwrap();
    model
        .set(texture, "Transparency", Value::Number(0.75))
        .unwrap();

    // A decal with no image, and a child that is no decal, add nothing.
    child(&mut model, "Decal", part);
    child(&mut model, "Folder", part);

    let surfaces = &blocks(&model)[0].surfaces;
    assert_eq!(surfaces.len(), 2);

    assert_eq!(surfaces[0].face, Face::Top);
    assert_eq!(&*surfaces[0].image, "mark");
    assert_eq!(surfaces[0].tiling, Tiling::Stretch);
    assert_eq!(surfaces[0].tint, Color::WHITE);
    assert_eq!(surfaces[0].transparency, 0.0);

    assert_eq!(surfaces[1].face, Face::Left);
    assert_eq!(&*surfaces[1].image, "grid");
    assert_eq!(
        surfaces[1].tiling,
        Tiling::Repeat {
            studs_per_tile: [8.0, 4.0],
            offset_studs: [1.5, 0.0]
        }
    );
    assert_eq!(surfaces[1].tint, Color::new(0.0, 0.0, 0.0));
    assert_eq!(surfaces[1].transparency, 0.75);
}

#[test]
fn a_part_holding_a_head_or_torso_mesh_is_drawn_as_that_shape() {
    let (mut model, workspace) = model();
    let mesh_type = |model: &DataModel, name: &str| {
        let item = model.class_db().enum_item("MeshType", name).unwrap();
        Value::enum_item("MeshType", item.value)
    };
    let turned = CFrame::from_orientation([0.0, 90.0, 0.0]).with_position([1.0, 2.0, 3.0]);
    let part = |model: &mut DataModel, mesh: Option<&str>| {
        let part = child(model, "Part", workspace);
        model.set(part, "CFrame", Value::CFrame(turned)).unwrap();
        let size = Value::Vector3([2.0, 1.0, 1.0]);
        model.set(part, "Size", size).unwrap();
        mesh.map(|name| {
            let mesh = child(model, "SpecialMesh", part);
            let value = mesh_type(model, name);
            model.set(mesh, "MeshType", value).unwrap();
            mesh
        })
    };
    part(&mut model, None);
    part(&mut model, Some("Head"));
    part(&mut model, Some("Sphere"));
    let scaled = part(&mut model, Some("Head")).unwrap();
    let scale = Value::Vector3([0.5, 1.25, 1.25]);
    model.set(scaled, "Scale", scale).unwrap();
    let offset = Value::Vector3([0.0, 0.5, 1.0]);
    model.set(scaled, "Offset", offset).unwrap();

    part(&mut model, Some("Torso"));
    let thin = part(&mut model, Some("Torso")).unwrap();
    let scale = Value::Vector3([1.0, 0.2, 1.0]);
    model.set(thin, "Scale", scale).unwrap();

    let blocks = blocks(&model);
    let shapes: Vec<Shape> = blocks.iter().map(|block| block.shape).collect();
    // Only a mesh of type `Head` or `Torso` changes how a part is drawn.
    assert_eq!(
        shapes,
        [
            Shape::Block,
            Shape::Head,
            Shape::Block,
            Shape::Head,
            Shape::Bevelled,
            Shape::Bevelled
        ]
    );
    // A bevel is 0.08 studs, and no more than a fifth of the shortest side.
    let bevels: Vec<f32> = blocks.iter().map(|block| block.bevel).collect();
    assert_eq!(bevels[..5], [0.0, 0.0, 0.0, 0.0, 0.08]);
    assert!((bevels[5] - 0.04).abs() < 1e-6);
    assert_eq!(blocks[1].size, [2.0, 1.0, 1.0]);
    assert_eq!(blocks[1].transform.position, [1.0, 2.0, 3.0]);
    // The mesh's `Scale` sizes the head and its `Offset` moves it, in the part's own
    // space: this part's +Z is the world's +X.
    assert_eq!(blocks[3].size, [1.0, 1.25, 1.25]);
    let at = blocks[3].transform.position;
    let wanted = [2.0, 2.5, 3.0];
    assert!(at.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-5));
    assert_eq!(blocks[3].transform.rotation, turned.rotation);
}

fn content(name: &str) -> Value {
    Value::Content(Some(name.into()))
}

#[test]
fn a_mesh_part_is_drawn_as_the_mesh_it_names() {
    let (mut model, workspace) = model();
    // With no mesh named it is a plain block.
    child(&mut model, "MeshPart", workspace);
    let part = child(&mut model, "MeshPart", workspace);
    model
        .set_unchecked(part, "MeshContent", content("mesh"))
        .unwrap();
    model
        .set_unchecked(part, "TextureContent", content("paint"))
        .unwrap();
    model.set(part, "DoubleSided", Value::Bool(true)).unwrap();
    let list = blocks(&model);
    assert!(list[0].model.is_none());
    let drawn = list[1].model.as_ref().unwrap();
    assert_eq!((&*drawn.mesh, drawn.fit), ("mesh", Fit::Fill));
    assert!(drawn.double_sided && drawn.pose.is_empty());
    let skin = drawn.skin.as_ref().unwrap();
    assert_eq!(skin.color.as_deref(), Some("paint"));
    assert_eq!(skin.alpha, AlphaMode::Overlay);
    assert!(skin.shines_as_material && skin.normal.is_none());

    // A surface appearance stands in for the part's own image, even with no colour.
    let look = child(&mut model, "SurfaceAppearance", part);
    for (property, name) in [
        ("NormalMapContent", "normal"),
        ("RoughnessMapContent", "rough"),
        ("MetalnessMapContent", "metal"),
    ] {
        model.set_unchecked(look, property, content(name)).unwrap();
    }
    let color = Value::Color3([0.5, 1.0, 0.25]);
    model.set(look, "Color", color).unwrap();
    for (name, wanted) in [
        ("Overlay", AlphaMode::Overlay),
        ("Transparency", AlphaMode::Transparency),
        ("TintMask", AlphaMode::TintMask),
    ] {
        let item = model.class_db().enum_item("AlphaMode", name).unwrap();
        let value = Value::enum_item("AlphaMode", item.value);
        model.set(look, "AlphaMode", value).unwrap();
        let list = blocks(&model);
        let skin = list[1].model.as_ref().unwrap().skin.clone().unwrap();
        assert_eq!(skin.alpha, wanted);
        assert_eq!(skin.color, None);
        assert_eq!(skin.normal.as_deref(), Some("normal"));
        assert_eq!(skin.roughness.as_deref(), Some("rough"));
        assert_eq!(skin.metalness.as_deref(), Some("metal"));
        assert_eq!(skin.tint, Color::new(0.5, 1.0, 0.25));
        assert!(!skin.shines_as_material);
    }
}

#[test]
fn the_bones_in_a_mesh_part_are_its_pose() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "MeshPart", workspace);
    model
        .set_unchecked(part, "MeshContent", content("mesh"))
        .unwrap();
    let low = child(&mut model, "Bone", part);
    let high = child(&mut model, "Bone", low);
    model.set(low, "Name", Value::string("low")).unwrap();
    model.set(high, "Name", Value::string("high")).unwrap();
    let turned = CFrame::from_orientation([0.0, 90.0, 0.0]).with_position([1.0, 0.0, 0.0]);
    model.set(low, "CFrame", Value::CFrame(turned)).unwrap();
    let ahead = CFrame::from_orientation([0.0; 3]).with_position([0.0, 0.0, 2.0]);
    model.set(high, "CFrame", Value::CFrame(ahead)).unwrap();
    let up = CFrame::from_orientation([0.0; 3]).with_position([0.0, 3.0, 0.0]);
    model.set(high, "Transform", Value::CFrame(up)).unwrap();
    let list = blocks(&model);
    let pose = &list[0].model.as_ref().unwrap().pose;
    let names: Vec<&str> = pose.iter().map(|(name, _)| &**name).collect();
    assert_eq!(names, ["low", "high"]);
    // The first bone's +Z is the part's +X.
    let at = pose[1].1.position;
    assert!(
        at.iter()
            .zip([3.0, 3.0, 0.0])
            .all(|(a, b)| (a - b).abs() < 1e-5),
        "{at:?}"
    );
}

#[test]
fn a_special_mesh_of_a_file_is_drawn_at_its_own_size() {
    let (mut model, workspace) = model();
    let part = child(&mut model, "Part", workspace);
    let mesh = child(&mut model, "SpecialMesh", part);
    let item = model.class_db().enum_item("MeshType", "FileMesh").unwrap();
    let value = Value::enum_item("MeshType", item.value);
    model.set(mesh, "MeshType", value).unwrap();
    // The names older places write, which stand for the newer ones.
    model
        .set_unchecked(mesh, "MeshId", Value::string("mesh"))
        .unwrap();
    model
        .set_unchecked(mesh, "TextureId", Value::string("paint"))
        .unwrap();
    model
        .set(mesh, "Scale", Value::Vector3([2.0, 3.0, 4.0]))
        .unwrap();
    model
        .set(mesh, "VertexColor", Value::Vector3([1.0, 0.5, 0.0]))
        .unwrap();
    let list = blocks(&model);
    assert_eq!(list[0].size, [2.0, 3.0, 4.0]);
    let drawn = list[0].model.as_ref().unwrap();
    assert_eq!((&*drawn.mesh, drawn.fit), ("mesh", Fit::Times));
    let skin = drawn.skin.as_ref().unwrap();
    assert_eq!(skin.color.as_deref(), Some("paint"));
    assert_eq!(skin.tint, Color::new(1.0, 0.5, 0.0));
}

#[test]
fn the_camera_is_the_one_the_workspace_names() {
    let (mut model, workspace) = model();
    assert_eq!(camera(&model), None);

    let other = child(&mut model, "Camera", workspace);
    model
        .set(
            other,
            "CFrame",
            Value::CFrame(CFrame::from_position([9.0; 3])),
        )
        .unwrap();
    assert_eq!(camera(&model), None);

    let current = child(&mut model, "Camera", workspace);
    let placed = CFrame::from_orientation([-20.0, 30.0, 0.0]).with_position([0.0, 10.0, 20.0]);
    model.set(current, "CFrame", Value::CFrame(placed)).unwrap();
    model
        .set(current, "FieldOfView", Value::Number(50.0))
        .unwrap();
    model
        .set(workspace, "CurrentCamera", Value::Instance(Some(current)))
        .unwrap();

    let seen = camera(&model).unwrap();
    assert_eq!(seen.transform.position, [0.0, 10.0, 20.0]);
    assert_eq!(seen.transform.rotation, placed.rotation);
    assert_eq!(seen.field_of_view, 50.0);
}

#[test]
fn a_part_that_casts_no_shadow_says_so() {
    let (mut model, workspace) = model();
    let quiet = child(&mut model, "Part", workspace);
    model.set(quiet, "CastShadow", Value::Bool(false)).unwrap();
    child(&mut model, "Part", workspace);
    let blocks = blocks(&model);
    assert!(!blocks[0].cast_shadow);
    assert!(blocks[1].cast_shadow);
}

#[test]
fn a_place_with_no_lighting_gets_plain_daylight() {
    let (model, _) = model();
    assert_eq!(lighting(&model), placewright_render::Lighting::default());
}

#[test]
fn lighting_is_read_from_the_service_and_its_children() {
    let (mut model, _) = model();
    let service = model.create_service("Lighting").unwrap();
    model.set(service, "ClockTime", Value::Number(6.5)).unwrap();
    model
        .set(service, "GeographicLatitude", Value::Number(41.73))
        .unwrap();
    model
        .set(service, "Brightness", Value::Number(2.5))
        .unwrap();
    model
        .set(service, "Ambient", Value::Color3([0.1, 0.2, 0.3]))
        .unwrap();
    model
        .set(service, "OutdoorAmbient", Value::Color3([0.4, 0.5, 0.6]))
        .unwrap();
    model
        .set(service, "ColorShift_Top", Value::Color3([0.5, 0.0, 0.0]))
        .unwrap();
    model
        .set(service, "GlobalShadows", Value::Bool(false))
        .unwrap();
    model
        .set(service, "ExposureCompensation", Value::Number(-1.0))
        .unwrap();

    let air = child(&mut model, "Atmosphere", service);
    model.set(air, "Density", Value::Number(0.3)).unwrap();
    model
        .set(air, "Color", Value::Color3([0.75, 0.5, 0.25]))
        .unwrap();

    let sky = child(&mut model, "Sky", service);
    model
        .set(sky, "SkyboxUpContent", Value::Content(Some("up".into())))
        .unwrap();
    model
        .set(sky, "SunTextureContent", Value::Content(Some("sun".into())))
        .unwrap();
    model
        .set(sky, "SunAngularSize", Value::Number(11.0))
        .unwrap();
    model
        .set(sky, "SkyboxDownContent", Value::Content(None))
        .unwrap();
    model.set(sky, "StarCount", Value::Int(1234)).unwrap();
    model
        .set(sky, "CelestialBodiesShown", Value::Bool(false))
        .unwrap();

    let light = lighting(&model);
    assert_eq!(light.sun_direction, sun_direction(6.5, 41.73f32 as f64));
    assert_eq!(light.moon_direction[1], -light.sun_direction[1]);
    assert_eq!(light.brightness, 2.5);
    assert_eq!(light.ambient, Color::new(0.1, 0.2, 0.3));
    assert_eq!(light.outdoor_ambient, Color::new(0.4, 0.5, 0.6));
    assert_eq!(light.color_shift_top, Color::new(0.5, 0.0, 0.0));
    assert!(!light.global_shadows);
    assert_eq!(light.exposure_compensation, -1.0);

    let air = light.atmosphere.unwrap();
    assert_eq!(air.density, 0.3);
    assert_eq!(air.color, Color::new(0.75, 0.5, 0.25));

    let sky = light.sky.unwrap();
    assert_eq!(sky.up.as_deref(), Some("up"));
    assert_eq!(sky.sun.as_deref(), Some("sun"));
    assert_eq!(sky.down, None);
    assert_eq!(sky.sun_angular_size, 11.0);
    assert_eq!(sky.star_count, 1234);
    assert!(!sky.celestial_bodies_shown);
}

#[test]
fn a_force_field_that_shows_is_a_glowing_ball_round_what_it_protects() {
    let (mut model, workspace) = model();
    let character = child(&mut model, "Model", workspace);
    let _arm = child(&mut model, "Part", character);
    let root = child(&mut model, "Part", character);
    model
        .set(root, "Name", Value::String("HumanoidRootPart".into()))
        .unwrap();
    let turned = CFrame::from_orientation([0.0, 90.0, 0.0]).with_position([1.0, 4.0, 3.0]);
    model.set(root, "CFrame", Value::CFrame(turned)).unwrap();
    assert_eq!(blocks(&model).len(), 2);

    let field = child(&mut model, "ForceField", character);
    let drawn = blocks(&model);
    assert_eq!(drawn.len(), 3);
    let ball = &drawn[2];
    assert_eq!(ball.transform, Transform::at([1.0, 4.0, 3.0]));
    assert_eq!(ball.size, [FORCE_FIELD_SIZE; 3]);
    assert_eq!(ball.shape, Shape::Bevelled);
    assert_eq!(ball.bevel, FORCE_FIELD_SIZE / 2.0);
    assert_eq!(ball.material, Material::ForceField);
    assert!(!ball.cast_shadow);

    // One that does not show is not drawn, and one in a part is as wide as holds it.
    model.set(field, "Visible", Value::Bool(false)).unwrap();
    assert_eq!(blocks(&model).len(), 2);
    model.set(field, "Visible", Value::Bool(true)).unwrap();
    model
        .set(root, "Size", Value::Vector3([2.0, 4.0, 1.0]))
        .unwrap();
    model.set_parent(field, Some(root)).unwrap();
    let drawn = blocks(&model);
    assert_eq!(drawn[2].size, [6.0; 3]);
    assert_eq!(drawn[2].transform.position, [1.0, 4.0, 3.0]);
}

#[test]
fn the_red_of_a_death_grows_as_it_takes_hold() {
    assert_eq!(death_vignette(0.0), None);
    let half = death_vignette(0.5).unwrap();
    let whole = death_vignette(1.0).unwrap();
    assert!(half.strength > 0.0 && half.strength < whole.strength);
    assert_eq!(death_vignette(2.0), Some(whole));
    assert!(whole.color.r > whole.color.g + whole.color.b);
}
