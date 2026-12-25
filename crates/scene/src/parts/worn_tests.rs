//! Clothes of tubes on a body of tubes, read from a tree, made and worn.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use placewright_core::made::Made;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_mesh::Mesh;
use placewright_render::Block;
use placewright_testkit::clothes::{body, dress, files};

use super::fitting::{Fitting, Piece};
use super::recipe::is_fitted;
use super::worn::Worn;

/// A tree with a body in it, and what makes its clothes.
struct Room {
    model: DataModel,
    workspace: InstanceId,
    body: InstanceId,
    fitting: Fitting,
    made: HashMap<Rc<str>, Option<Mesh>>,
    /// How many meshes were made in all.
    count: usize,
}

impl Room {
    fn new(wide: f32) -> Room {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let body = body(&mut model, workspace, wide);
        Room {
            model,
            workspace,
            body,
            fitting: Fitting::default(),
            made: HashMap::new(),
            count: 0,
        }
    }

    fn set(&mut self, id: InstanceId, property: &str, value: Value) {
        self.model.set_unchecked(id, property, value).unwrap();
    }

    fn part(&self, name: &str) -> InstanceId {
        let found = self.model.find_first_child(self.body, name);
        found.unwrap().unwrap()
    }

    /// What one frame draws of a part.
    fn drawn(&self, part: InstanceId) -> Block {
        let parts = self.model.descendants(self.workspace).unwrap();
        let mut parts = parts
            .into_iter()
            .filter(|id| self.model.is_a(*id, "BasePart") == Ok(true));
        let at = parts.position(|id| id == part).unwrap();
        crate::blocks(&self.model).swap_remove(at)
    }

    fn mesh(&self, part: InstanceId) -> Rc<str> {
        self.drawn(part).model.unwrap().mesh
    }

    /// Makes all that a frame asks for.
    fn make(&mut self) {
        crate::blocks(&self.model);
        self.fitting.follow(Worn::of(&self.model));
        let files: HashMap<_, _> = files().into_iter().collect();
        for (piece, _) in self.fitting.begin() {
            let came = match files.get(&*piece) {
                Some(file) => Piece::Mesh(Arc::new(placewright_mesh::read(file).unwrap())),
                None => Piece::Gone,
            };
            self.fitting.take(&piece, came);
        }
        while let Some((name, work)) = self.fitting.next(&Made::of(&self.model)) {
            let mesh = work();
            self.fitting.given(&name, mesh.is_some());
            self.made.insert(name, mesh);
            self.count += 1;
        }
    }

    /// Draws until all is made, and gives how wide a part is drawn: the least and the
    /// most over its corners.
    fn width(&mut self, part: InstanceId) -> (f32, f32) {
        // The mesh wanted is made in one frame and shown in the next.
        self.make();
        self.make();
        let mesh = self.mesh(part);
        assert!(is_fitted(&mesh), "{mesh} is not fitted");
        let mesh = self.made[&mesh].as_ref().unwrap();
        let wide = mesh.vertices.iter().map(|vertex| {
            let [x, _, z] = vertex.position;
            x.hypot(z)
        });
        wide.fold((f32::INFINITY, 0.0), |(low, high), n| {
            (low.min(n), high.max(n))
        })
    }

    fn is_wide(&mut self, part: InstanceId, wanted: f32) {
        let (low, high) = self.width(part);
        let is = |n: f32| (n - wanted).abs() < 0.03;
        assert!(is(low) && is(high), "{low} to {high} is not {wanted}");
    }
}

#[test]
fn a_garment_is_as_wide_as_what_wears_it_and_changes_with_it() {
    let mut room = Room::new(1.5);
    let (cloth, _) = dress(&mut room.model, room.body, 1);
    room.is_wide(cloth, 1.6);
    let block = room.drawn(cloth);
    assert_eq!(block.size, [1.0; 3], "it is made as large as it is drawn");
    // The body grows.
    for name in ["lower", "upper"] {
        let part = room.part(name);
        room.set(part, "Size", Value::Vector3([4.0, 2.0, 4.0]));
    }
    room.is_wide(cloth, 2.1);
}

#[test]
fn a_garment_is_fitted_once_and_follows_the_limbs_from_then_on() {
    let mut room = Room::new(1.5);
    let (cloth, _) = dress(&mut room.model, room.body, 1);
    room.width(cloth);
    let mesh = room.mesh(cloth);
    let before = room.drawn(cloth).model.unwrap().pose;
    assert_eq!(before.len(), 2, "one bone for each limb");
    assert!((before[0].1.position[1] + 1.0).abs() < 1e-4);
    // The upper part leans over, and the garment's own part with it.
    let (upper, lean) = (room.part("upper"), [0.5, 1.0, 0.0]);
    let at = |position| {
        Value::CFrame(CFrame {
            position,
            ..CFrame::IDENTITY
        })
    };
    room.set(upper, "CFrame", at(lean));
    room.set(cloth, "CFrame", at([0.5, 0.0, 0.0]));
    room.make();
    let after = room.drawn(cloth).model.unwrap().pose;
    assert!((after[0].1.position[0] + 0.5).abs() < 1e-4, "{after:?}");
    assert!(after[1].1.position[0].abs() < 1e-4, "{after:?}");
    assert_eq!((room.mesh(cloth), room.count), (mesh, 1));
}

#[test]
fn bodies_alike_share_one_mesh_and_the_last_to_leave_lets_it_go() {
    let mut room = Room::new(1.5);
    let (cloth, _) = dress(&mut room.model, room.body, 1);
    let other = body(&mut room.model, room.workspace, 1.5);
    let (second, _) = dress(&mut room.model, other, 1);
    room.width(cloth);
    assert_eq!(room.mesh(cloth), room.mesh(second));
    assert_eq!(room.count, 1);
    room.model.destroy(other).unwrap();
    room.make();
    let name = room.mesh(cloth);
    assert!(room.fitting.wants(&name));
    room.model.destroy(room.body).unwrap();
    crate::blocks(&room.model);
    let gone = room.fitting.follow(Worn::of(&room.model));
    assert_eq!(gone, Some(vec![name]));
}

#[test]
fn a_layer_lies_on_those_below_it_by_their_order() {
    let mut room = Room::new(1.0);
    let (over, layer) = dress(&mut room.model, room.body, 2);
    let (under, below) = dress(&mut room.model, room.body, 1);
    room.is_wide(under, 1.1);
    room.is_wide(over, 1.3);
    room.set(below, "Order", Value::Int(3));
    room.is_wide(under, 1.3);
    room.is_wide(over, 1.1);
    // One that is off lifts nothing, and hangs as it was made.
    room.set(layer, "Enabled", Value::Bool(false));
    room.is_wide(under, 1.1);
    assert_eq!(&*room.mesh(over), "cloth");
    assert_eq!(room.drawn(over).size, [2.2, 4.0, 2.2]);
}

#[test]
fn a_garment_with_a_cage_missing_hangs_as_it_was_made() {
    let mut room = Room::new(1.5);
    let (cloth, layer) = dress(&mut room.model, room.body, 1);
    // In the tree it is there, and in the game's files it is not.
    let content = |name: &str| Value::Content(Some(name.into()));
    room.set(layer, "ReferenceMeshContent", content("lost"));
    room.make();
    assert_eq!(&*room.mesh(cloth), "cloth");
    room.set(layer, "ReferenceMeshContent", Value::Content(None));
    room.make();
    assert_eq!(&*room.mesh(cloth), "cloth");
    room.set(layer, "ReferenceMeshContent", content("inner"));
    room.is_wide(cloth, 1.6);
}

#[test]
fn the_last_fit_is_worn_until_the_next_is_made() {
    let mut room = Room::new(1.5);
    let (cloth, layer) = dress(&mut room.model, room.body, 1);
    room.width(cloth);
    let first = room.mesh(cloth);
    room.set(layer, "Puffiness", Value::Number(0.0));
    assert_eq!(room.mesh(cloth), first);
    room.make();
    assert_ne!(room.mesh(cloth), first);
}

#[test]
fn a_body_that_comes_apart_keeps_its_clothes_on() {
    let mut room = Room::new(1.5);
    let (cloth, _) = dress(&mut room.model, room.body, 1);
    room.width(cloth);
    let mesh = room.mesh(cloth);
    let joints = room.model.descendants(room.body).unwrap();
    for joint in joints {
        if room.model.is_a(joint, "JointInstance") == Ok(true) {
            room.model.destroy(joint).unwrap();
        }
    }
    room.make();
    assert_eq!((room.mesh(cloth), room.count), (mesh, 1));
    assert_eq!(room.drawn(cloth).model.unwrap().pose.len(), 2);
}

/// As a model dressed by hand is.
#[test]
fn a_weld_constraint_dresses_a_model_too() {
    let mut room = Room::new(1.5);
    let (cloth, _) = dress(&mut room.model, room.body, 1);
    let upper = room.part("upper");
    let weld = room.model.find_first_child(upper, "Weld").unwrap().unwrap();
    room.model.destroy(weld).unwrap();
    room.make();
    assert_eq!(&*room.mesh(cloth), "cloth", "nothing holds it to the body");
    let weld = room.model.create("WeldConstraint").unwrap();
    room.set(weld, "Part0", Value::Instance(Some(upper)));
    room.set(weld, "Part1", Value::Instance(Some(cloth)));
    room.model.set_parent(weld, Some(cloth)).unwrap();
    room.is_wide(cloth, 1.6);
}

#[test]
fn a_wrap_deformer_gives_a_part_another_shape_and_clothes_fit_that() {
    let mut room = Room::new(1.0);
    let (cloth, _) = dress(&mut room.model, room.body, 1);
    for name in ["lower", "upper"] {
        let part = room.part(name);
        let deformer = room.model.create("WrapDeformer").unwrap();
        let cage = Value::Content(Some(name.into()));
        room.set(deformer, "CageMeshContent", cage);
        // The same surface a quarter of a stud to the side.
        let aside = CFrame {
            position: [0.25, 0.0, 0.0],
            ..CFrame::IDENTITY
        };
        room.set(deformer, "CageOrigin", Value::CFrame(aside));
        room.model.set_parent(deformer, Some(part)).unwrap();
    }
    room.width(cloth);
    for part in [cloth, room.part("upper")] {
        let mesh = room.made[&room.mesh(part)].as_ref().unwrap();
        let ends = mesh.vertices.iter().map(|vertex| vertex.position[0]);
        let (low, high) = ends.fold((f32::MAX, f32::MIN), |(low, high), n| {
            (low.min(n), high.max(n))
        });
        assert!(((low + high) / 2.0 - 0.25).abs() < 0.02, "{low} to {high}");
    }
}

/// The image of a `Decal` with a `WrapTextureTransfer` is laid on the head's mesh as the
/// cage has it, on a block of its own over the head.
#[test]
fn an_image_drawn_for_a_cage_is_laid_on_what_the_cage_is_round() {
    let mut room = Room::new(1.0);
    let head = room.part("upper");
    let mut paint = |image: &str, order: i64| {
        let decal = room.model.create("Decal").unwrap();
        let named = Value::Content(Some(image.into()));
        room.set(decal, "TextureContent", named);
        room.set(decal, "ZIndex", Value::Int(order));
        room.model.set_parent(decal, Some(head)).unwrap();
        decal
    };
    let (over, under) = (paint("lips", 2), paint("cheeks", 1));
    let usual = room.drawn(head).surfaces.len();
    assert_eq!(usual, 2, "a decal without one is drawn on a face");
    let transfers = [over, under].map(|decal| {
        let transfer = room.model.create("WrapTextureTransfer").unwrap();
        room.model.set_parent(transfer, Some(decal)).unwrap();
        transfer
    });
    let laid = |room: &Room| -> Vec<Block> {
        let shows = |block: &Block, image: &str| {
            let skin = block.model.as_ref().and_then(|model| model.skin.as_ref());
            skin.is_some_and(|skin| skin.color.as_deref() == Some(image))
        };
        let blocks = crate::blocks(&room.model);
        let named = ["cheeks", "lips"].map(|image| {
            let found = blocks.iter().find(|block| shows(block, image));
            found.cloned()
        });
        named.into_iter().flatten().collect()
    };
    assert_eq!(room.drawn(head).surfaces.len(), 0);
    assert!(laid(&room).is_empty(), "it is still to be made");
    room.make();
    let far = |room: &Room, block: &Block| {
        let mesh = room.made[&block.model.as_ref().unwrap().mesh].clone();
        let at = mesh.unwrap().vertices[0].position;
        at[0].hypot(at[2])
    };
    let both = laid(&room);
    assert_eq!(both.len(), 2);
    assert!(both.iter().all(|block| block.size == [1.0; 3]));
    assert!(both.iter().all(|block| !block.cast_shadow));
    assert!(both.iter().all(|block| block.transparency > 0.0));
    assert!(far(&room, &both[1]) > far(&room, &both[0]));

    // With bounds, only what is within them is left.
    let count = |room: &Room, block: &Block| {
        let name = &block.model.as_ref().unwrap().mesh;
        room.made[name].as_ref().unwrap().triangles.len()
    };
    let whole = count(&room, &both[1]);
    room.set(transfers[0], "UVMinBound", Value::Vector2([0.0, 0.0]));
    room.set(transfers[0], "UVMaxBound", Value::Vector2([0.2, 1.0]));
    room.make();
    assert!(count(&room, &laid(&room)[1]) < whole);

    // It goes where the head goes, and shows nothing once the decal is clear or the
    // cage it was drawn for is not to be had.
    room.set(
        head,
        "CFrame",
        Value::CFrame(CFrame {
            position: [5.0, 6.0, 7.0],
            ..CFrame::IDENTITY
        }),
    );
    assert_eq!(laid(&room)[0].transform.position, [5.0, 6.0, 7.0]);
    room.set(under, "Transparency", Value::Number(1.0));
    assert_eq!(laid(&room).len(), 1);
    let lost = Value::Content(Some("lost".into()));
    room.set(transfers[0], "ReferenceCageMeshContent", lost);
    room.make();
    assert!(laid(&room).is_empty());
    // With no transfer it is a decal like any other.
    for transfer in transfers {
        room.model.destroy(transfer).unwrap();
    }
    assert_eq!(room.drawn(head).surfaces.len(), usual);
}

/// Room is made among the meshes of the game once there are many, and what a cage names
/// stays.
#[test]
fn a_mesh_only_a_cage_names_is_kept() {
    let mut room = Room::new(1.0);
    let (_, layer) = dress(&mut room.model, room.body, 1);
    let target = room.model.instances_of("WrapTarget").next().unwrap();
    let made = Made::of(&room.model);
    let mut named = Vec::new();
    for (id, property) in [
        (layer, "CageMeshContent"),
        (layer, "ReferenceMeshContent"),
        (target, "CageMeshContent"),
    ] {
        let file = made.add(vec![named.len() as u8]);
        room.set(id, property, Value::Content(Some(file.clone())));
        named.push(file);
    }
    let lost = made.add(vec![9; 33 << 20]);
    made.tidy(&room.model);
    assert!(made.file(&lost).is_none());
    assert!(named.iter().all(|file| made.file(file).is_some()));
}

/// Not a check: prints what a frame costs with twenty dressed characters, beside the
/// same with the garments hung as they were made, and what fitting one takes. Run it with
/// `cargo test -p placewright-scene --release -- --ignored --nocapture dressed`.
#[test]
#[ignore = "a measurement, not a check"]
// A test runs on this machine alone, where there is a clock.
#[allow(clippy::disallowed_types)]
fn the_cost_of_twenty_dressed_characters() {
    // At -1 there is not even a `WrapLayer`.
    for layers in [-1, 0, 3] {
        let mut room = Room::new(1.0);
        for number in 0..20 {
            // No two alike, so that no mesh is shared.
            let body = body(&mut room.model, room.workspace, 1.0 + number as f32 * 0.01);
            for order in 0..3 {
                let (_, layer) = dress(&mut room.model, body, order);
                room.set(layer, "Enabled", Value::Bool(order < layers));
                if layers < 0 {
                    room.model.destroy(layer).unwrap();
                }
            }
        }
        let started = std::time::Instant::now();
        room.make();
        let making = started.elapsed().as_secs_f64() * 1e3;
        let frames = 2000;
        let parts = room.model.instances_of("MeshPart").collect::<Vec<_>>();
        let mut spent = 0.0;
        for frame in 0..frames {
            // Every part moves at every frame, as those of a crowd that walks do.
            for part in &parts {
                let mut at = room.model.read(*part).cframe("CFrame").unwrap();
                at.position[0] = frame as f32 * 0.01;
                room.set(*part, "CFrame", Value::CFrame(at));
            }
            let started = std::time::Instant::now();
            let blocks = crate::blocks(&room.model);
            spent += started.elapsed().as_secs_f64();
            assert!(blocks.len() >= 100);
        }
        println!(
            "{layers} of 3 garments fitted: {:.1} microseconds a frame, {making:.1} ms to make {}",
            spent / f64::from(frames) * 1e6,
            room.count
        );
    }
}
