//! Parts made of others: what they are, where they stand and what they take along.

use std::rc::Rc;

use placewright_core::made::{mesh_of, middle_of, split, Made as Store};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_mesh::{Join, Mesh, Solid};
use placewright_solid::{
    apply_mesh, constraints_to_preserve, mesh_part, mesh_size, sites, substitute_geometry, Around,
    Fragments, Keep, Kept, Made, Options, Welds, Work,
};

struct World {
    model: DataModel,
}

impl World {
    fn new() -> World {
        let classes = Rc::new(placewright_classdata::class_db());
        World {
            model: DataModel::new(classes),
        }
    }

    fn set(&mut self, id: InstanceId, name: &str, value: Value) {
        self.model.set_unchecked(id, name, value).unwrap();
    }

    fn part(&mut self, size: [f32; 3], at: [f32; 3]) -> InstanceId {
        let part = self.model.create("Part").unwrap();
        self.set(part, "Size", Value::Vector3(size));
        let frame = CFrame::from_position(at);
        self.set(part, "CFrame", Value::CFrame(frame));
        part
    }

    fn child(&mut self, class: &str, of: InstanceId) -> InstanceId {
        let child = self.model.create(class).unwrap();
        self.model.set_parent(child, Some(of)).unwrap();
        child
    }

    fn join(
        &mut self,
        main: InstanceId,
        others: &[InstanceId],
        how: Join,
        options: Options,
    ) -> Result<Vec<InstanceId>, String> {
        let work = Work::join(&self.model, main, others, how, options)?;
        Ok(parts(work.run(&mut self.model)?.unwrap()))
    }

    fn mesh(&self, part: InstanceId) -> Mesh {
        let name = mesh_of(self.model.read(part)).unwrap();
        let bytes = Store::of(&self.model).file(&name).unwrap();
        placewright_mesh::read(&bytes).unwrap()
    }

    /// The volume of a part's mesh as large as the part, and whether it is closed.
    fn volume(&self, part: InstanceId) -> f64 {
        let solid = Solid::of_mesh(&self.mesh(part), [0; 3]);
        assert!(solid.is_closed());
        solid.volume()
    }

    fn size(&self, part: InstanceId) -> [f32; 3] {
        self.model.read(part).vector("Size").unwrap()
    }

    fn position(&self, part: InstanceId) -> [f32; 3] {
        self.model.read(part).cframe("CFrame").unwrap().position
    }
}

fn parts(made: Vec<Made>) -> Vec<InstanceId> {
    made.into_iter().map(|made| made.part).collect()
}

#[track_caller]
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3 * b.abs().max(1.0), "{a} is not {b}");
}

/// As `BasePart`'s own methods make them.
fn centred() -> Options {
    Options {
        split: false,
        in_place: false,
        ..Options::default()
    }
}

#[test]
fn a_box_is_cut_from_a_box() {
    let mut world = World::new();
    let main = world.part([8.0, 4.0, 8.0], [100.0, 10.0, -30.0]);
    let red = Value::Color3([1.0, 0.0, 0.0]);
    world.set(main, "Color", red.clone());
    world.set(main, "Anchored", Value::Bool(true));
    let cutter = world.part([4.0, 9.0, 4.0], [102.0, 10.0, -30.0]);
    let made = world
        .join(main, &[cutter], Join::Subtract, centred())
        .unwrap();
    let [made] = made[..] else { panic!("{made:?}") };
    near(world.volume(made), 8.0 * 4.0 * 8.0 - 4.0 * 4.0 * 4.0);
    let read = world.model.read(made);
    assert!(read.is("UnionOperation"));
    assert_eq!(read.text("Name").as_deref(), Some("Union"));
    assert_eq!(read.value("Color"), Some(red));
    assert!(read.flag("Anchored", false));
    assert_eq!(world.model.parent(made), Ok(None));
    assert_eq!(world.size(made), [8.0, 4.0, 8.0]);
    assert_eq!(world.position(made), [100.0, 10.0, -30.0]);
    let mesh = world.mesh(made);
    assert_eq!(read.whole("TriangleCount", 0), mesh.triangles.len() as i64);
    assert!(mesh.triangles.len() <= 60, "{}", mesh.triangles.len());
    // The walls of the hole have the colour of what cut it.
    let red = |v: &&placewright_mesh::Vertex| v.color == [255, 0, 0, 255];
    let count = mesh.vertices.iter().filter(red).count();
    assert!(count > 0 && count < mesh.vertices.len());
    // The parts it is of are left as they were.
    assert!(world.model.contains(main) && world.model.contains(cutter));
}

#[test]
fn spheres_are_joined() {
    let mut world = World::new();
    let ball = |world: &mut World, x: f32| {
        let part = world.part([4.0; 3], [x, 0.0, 0.0]);
        let shape = world.model.class_db().enum_item("PartType", "Ball");
        let value = Value::Enum(placewright_core::value::EnumValue {
            enum_name: "PartType".into(),
            value: shape.unwrap().value,
        });
        world.set(part, "Shape", value);
        part
    };
    let (one, two) = (ball(&mut world, 0.0), ball(&mut world, 2.0));
    let joined = world.join(one, &[two], Join::Union, centred()).unwrap();
    let crossed = world.join(one, &[two], Join::Intersect, centred()).unwrap();
    // Each is of volume 32π/3, and the lens in both, two caps one high, of 10π/3.
    let (whole, lens) = (world.volume(joined[0]), world.volume(crossed[0]));
    let pi = std::f64::consts::PI;
    assert!((whole / (54.0 * pi / 3.0) - 1.0).abs() < 0.03, "{whole}");
    assert!((lens / (10.0 * pi / 3.0) - 1.0).abs() < 0.05, "{lens}");
    let read = world.model.read(crossed[0]);
    assert!(read.is("IntersectOperation"));
    assert_eq!(read.text("Name").as_deref(), Some("Intersect"));
    assert_eq!(world.position(joined[0]), [1.0, 0.0, 0.0]);
}

#[test]
fn nothing_in_both_makes_nothing() {
    let mut world = World::new();
    let one = world.part([2.0; 3], [0.0; 3]);
    let two = world.part([2.0; 3], [9.0, 0.0, 0.0]);
    let made = world.join(one, &[two], Join::Intersect, centred());
    assert_eq!(made, Ok(Vec::new()));
    let made = world.join(one, &[one], Join::Subtract, Options::default());
    assert_eq!(made, Ok(Vec::new()));
}

#[test]
fn a_negated_part_is_cut_from_what_it_is_joined_with() {
    let mut world = World::new();
    let main = world.part([4.0; 3], [0.0; 3]);
    let more = world.part([4.0; 3], [4.0, 0.0, 0.0]);
    let hole = world.part([8.0, 1.0, 1.0], [2.0, 0.0, 0.0]);
    world.model.add_tag(hole, "rbxNegate").unwrap();
    let made = world
        .join(main, &[hole, more], Join::Union, centred())
        .unwrap();
    near(world.volume(made[0]), 128.0 - 8.0);
}

#[test]
fn the_bodies_of_a_cut_part_keep_its_frame() {
    let mut world = World::new();
    let main = world.part([10.0, 2.0, 2.0], [50.0, 5.0, 0.0]);
    let turned = CFrame::from_orientation([0.0, 90.0, 0.0]).with_position([50.0, 5.0, 0.0]);
    world.set(main, "CFrame", Value::CFrame(turned));
    let saw = world.part([4.0, 4.0, 2.0], [50.0, 5.0, 1.0]);
    let made = world
        .join(main, &[saw], Join::Subtract, Options::default())
        .unwrap();
    assert_eq!(made.len(), 2);
    let mut ends = Vec::new();
    for part in made {
        let read = world.model.read(part);
        assert_eq!(read.cframe("CFrame"), Some(turned));
        let middle = turned.point_to_world(middle_of(read));
        ends.push((middle[2].round(), world.volume(part).round()));
        // A cut of one that lies off its middle is where the eye sees it.
        let end = world.part([1.0, 9.0, 9.0], [0.0; 3]);
        world.set(
            end,
            "CFrame",
            Value::CFrame(turned.with_position([50.0, 5.0, ends.last().unwrap().0])),
        );
        let both = world
            .join(part, &[end], Join::Intersect, centred())
            .unwrap();
        near(world.volume(both[0]), 4.0);
    }
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(ends, [(-3.0, 20.0), (4.0, 12.0)]);
}

#[test]
fn a_mesh_makes_meshes_and_keeps_its_image() {
    let mut world = World::new();
    let mut cube = Solid::block().into_mesh();
    for vertex in &mut cube.vertices {
        vertex.uv = [vertex.position[0] + 0.5, 1.0];
        vertex.color = [255; 4];
    }
    let name = Store::of(&world.model).add(cube.write());
    let main = mesh_part(&mut world.model, &name, &Options::default());
    let main = main.unwrap().unwrap();
    assert_eq!(world.size(main), [1.0; 3]);
    assert_eq!(mesh_size(&world.model, main), Some([1.0; 3]));
    world.set(main, "Size", Value::Vector3([6.0; 3]));
    let image = Value::Content(Some("rbxassetid://5".into()));
    world.set(main, "TextureContent", image.clone());
    world.set(main, "Color", Value::Color3([0.5; 3]));
    let cutter = world.part([2.0, 9.0, 2.0], [0.0; 3]);
    world.set(cutter, "Color", Value::Color3([0.0, 0.0, 1.0]));
    let made = world
        .join(main, &[cutter], Join::Subtract, Options::default())
        .unwrap();
    near(world.volume(made[0]), 216.0 - 24.0);
    let read = world.model.read(made[0]);
    assert!(read.is("MeshPart"));
    assert_eq!(read.value("Color"), Some(Value::Color3([1.0; 3])));
    assert_eq!(read.value("TextureContent"), Some(image));
    let mesh = world.mesh(made[0]);
    for vertex in &mesh.vertices {
        let of_main = vertex.color == [255; 4] && vertex.uv[1] == 1.0;
        let of_cutter = vertex.color == [0, 0, 255, 255] && vertex.uv == [0.0; 2];
        assert!(of_main || of_cutter, "{vertex:?}");
    }
}

#[test]
fn a_mesh_that_is_open_is_refused() {
    let mut world = World::new();
    let mut open = Solid::block().into_mesh();
    open.triangles.truncate(8);
    let name = Store::of(&world.model).add(open.write());
    let main = mesh_part(&mut world.model, &name, &Options::default());
    let main = main.unwrap().unwrap();
    let other = world.part([1.0; 3], [0.0; 3]);
    let why = world
        .join(main, &[other], Join::Union, Options::default())
        .unwrap_err();
    assert!(why.contains("not watertight"), "{why}");
}

#[test]
fn a_mesh_of_the_pack_is_waited_for() {
    let mut world = World::new();
    let main = world.model.create("MeshPart").unwrap();
    let name = Value::Content(Some("rbxassetid://7".into()));
    world.set(main, "MeshContent", name);
    let other = world.part([1.0; 3], [0.0; 3]);
    let work = Work::join(&world.model, main, &[other], Join::Union, centred()).unwrap();
    assert_eq!(work.run(&mut world.model), Ok(None));
    let store = Store::of(&world.model);
    assert_eq!(store.take_wanted().len(), 1);
    store.give(
        "rbxassetid://7",
        Ok(Solid::ball().into_mesh().write().into()),
    );
    let made = work.run(&mut world.model).unwrap().unwrap();
    assert_eq!(made.len(), 1);
}

#[test]
fn a_part_is_swept() {
    let mut world = World::new();
    let blade = world.part([1.0, 1.0, 6.0], [0.0; 3]);
    let through: Vec<CFrame> = [0.0, 4.0, 8.0]
        .map(|x| CFrame::from_position([20.0 + x, 3.0, 0.0]))
        .to_vec();
    let work = Work::sweep(&world.model, blade, through, Options::default()).unwrap();
    let made = parts(work.run(&mut world.model).unwrap().unwrap());
    let [swept] = made[..] else {
        panic!("{made:?}")
    };
    assert!(world.model.read(swept).is("MeshPart"));
    near(world.volume(swept), 54.0);
    assert_eq!(world.position(swept), [24.0, 3.0, 0.0]);
}

#[test]
fn a_part_is_broken_into_pieces() {
    let mut world = World::new();
    let main = world.part([8.0, 4.0, 2.0], [10.0, 0.0, 0.0]);
    let mut state = 7_u32;
    let mut random = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(state) / f64::from(u32::MAX)
    };
    let all = sites(&world.model, main, None, None, &mut random).unwrap();
    assert_eq!(all.outside, None);
    let groups: Vec<_> = all.each.iter().map(|at| vec![*at]).collect();
    let work = Fragments::new(&world.model, main, &groups, false, Options::default()).unwrap();
    let made = work.run(&mut world.model).unwrap().unwrap();
    assert!(made.len() > 3, "{}", made.len());
    let sum: f64 = made.iter().map(|made| world.volume(made.part)).sum();
    near(sum, 64.0);
    // Joined again they are the part.
    let (main, others) = (made[0].part, parts(made[1..].to_vec()));
    let whole = world.join(main, &others, Join::Union, centred()).unwrap();
    near(world.volume(whole[0]), 64.0);

    // About a corner alone, the first group is all the rest.
    let around = Around {
        origin: [14.0, 2.0, 1.0],
        radius: 2.0,
    };
    let main = world.part([8.0, 4.0, 2.0], [10.0, 0.0, 0.0]);
    let some = sites(&world.model, main, None, Some(around), &mut random).unwrap();
    let mut groups = vec![some.outside.unwrap()];
    groups.extend(some.each.iter().map(|at| vec![*at]));
    let work = Fragments::new(&world.model, main, &groups, true, Options::default()).unwrap();
    let made = work.run(&mut world.model).unwrap().unwrap();
    let volume = |of: &Made| world.volume(of.part);
    near(made.iter().map(volume).sum(), 64.0);
    let rest: f64 = made.iter().filter(|of| of.index == 0).map(volume).sum();
    assert!(rest > 40.0 && rest < 64.0, "{rest}");
    let fidelity = |of: &Made| world.model.read(of.part).item("CollisionFidelity", 0);
    assert!(made.iter().all(|of| (fidelity(of) == 1) == (of.index > 0)));
}

#[test]
fn a_union_is_taken_apart() {
    let mut world = World::new();
    let one = world.part([2.0; 3], [0.0; 3]);
    let two = world.part([2.0, 2.0, 4.0], [9.0, 0.0, 0.0]);
    let options = Options {
        split: false,
        ..Options::default()
    };
    let whole = world.join(one, &[two], Join::Union, options).unwrap()[0];
    let single = world.join(one, &[], Join::Union, centred()).unwrap()[0];
    let work = Work::split(&world.model, &[single, whole], Options::default()).unwrap();
    let made = work.run(&mut world.model).unwrap().unwrap();
    // One of a single body has no entry.
    assert_eq!(
        made.iter().map(|made| made.index).collect::<Vec<_>>(),
        [1, 1]
    );
    let mut volumes: Vec<f64> = made.iter().map(|made| world.volume(made.part)).collect();
    volumes.sort_by(f64::total_cmp);
    near(volumes[0], 8.0);
    near(volumes[1], 16.0);
    assert!(Work::split(&world.model, &[one], Options::default()).is_err());
}

#[test]
fn geometry_is_given_to_another() {
    let mut world = World::new();
    let one = world.part([4.0; 3], [0.0; 3]);
    let two = world.part([4.0; 3], [2.0, 0.0, 0.0]);
    let old = world.join(one, &[], Join::Union, centred()).unwrap()[0];
    let new = world.join(one, &[two], Join::Union, centred()).unwrap()[0];
    world.set(old, "Name", Value::string("Wall"));
    world.set(new, "UnscaledVolume", Value::Number(90.0));
    let weight = |world: &World| world.model.read(old).any_number("UnscaledVolume");
    substitute_geometry(&mut world.model, old, new).unwrap();
    assert_eq!(weight(&world), Some(90.0));
    // What the file said of the solid it had is not true of the one it is given.
    let other = world.join(one, &[two], Join::Union, centred()).unwrap()[0];
    substitute_geometry(&mut world.model, old, other).unwrap();
    assert!(weight(&world).unwrap().is_nan());
    near(world.volume(old), 96.0);
    assert_eq!(world.size(old), [6.0, 4.0, 4.0]);
    assert_eq!(world.position(old), [0.0; 3]);
    let name = world.model.name(old).unwrap();
    assert_eq!(&*name, "Wall");
    assert!(substitute_geometry(&mut world.model, old, one).is_err());

    let (a, b) = ("rbxassetid://1", "rbxassetid://2");
    let [from, to] = [a, b].map(|name| {
        let part = world.model.create("MeshPart").unwrap();
        world.set(part, "MeshContent", Value::Content(Some(name.into())));
        part
    });
    apply_mesh(&mut world.model, to, from).unwrap();
    let name = mesh_of(world.model.read(to)).unwrap();
    assert_eq!(split(&name).0, a);
    assert!(apply_mesh(&mut world.model, to, old).is_err());
}

#[test]
fn attachments_and_welds_go_to_the_piece_they_are_on() {
    let mut world = World::new();
    let main = world.part([10.0, 2.0, 2.0], [0.0; 3]);
    let root = world.model.root();
    world.model.set_parent(main, Some(root)).unwrap();
    let floor = world.part([2.0, 2.0, 2.0], [4.0, -2.0, 0.0]);
    let at = |world: &mut World, x: f32| {
        let attachment = world.child("Attachment", main);
        let frame = CFrame::from_position([x, 1.0, 0.0]);
        world.set(attachment, "CFrame", Value::CFrame(frame));
        attachment
    };
    let (left, middle, idle) = (
        at(&mut world, -4.0),
        at(&mut world, 0.0),
        at(&mut world, 4.0),
    );
    let hinge = world.child("HingeConstraint", main);
    world.set(hinge, "Attachment0", Value::Instance(Some(left)));
    let rope = world.child("RopeConstraint", main);
    world.set(rope, "Attachment1", Value::Instance(Some(middle)));
    let weld = world.child("WeldConstraint", main);
    world.set(weld, "Part0", Value::Instance(Some(floor)));
    world.set(weld, "Part1", Value::Instance(Some(main)));
    let apart = world.child("NoCollisionConstraint", main);
    world.set(apart, "Part0", Value::Instance(Some(main)));
    world.set(apart, "Part1", Value::Instance(Some(floor)));
    let saw = world.part([4.0; 3], [0.0; 3]);
    let made = world
        .join(main, &[saw], Join::Subtract, Options::default())
        .unwrap();
    let is_left = |id: &InstanceId| middle_of(world.model.read(*id))[0] < 0.0;
    let on_left = *made.iter().find(|id| is_left(id)).unwrap();
    let on_right = *made.iter().find(|id| !is_left(id)).unwrap();
    let kept = constraints_to_preserve(&world.model, main, &made, Keep::default()).unwrap();
    let attachment = |attachment, constraint, to| Kept::Attachment {
        attachment,
        constraint,
        to,
    };
    assert!(kept.contains(&attachment(left, Some(hinge), Some(on_left))));
    assert!(kept.contains(&attachment(middle, Some(rope), None)));
    assert!(kept.contains(&attachment(idle, None, None)));
    assert!(kept.contains(&Kept::Weld {
        weld,
        to: Some(on_right),
        ends: [Some(floor), Some(on_right)],
    }));
    for part in [on_left, on_right] {
        assert!(kept.contains(&Kept::NoCollision {
            constraint: apart,
            to: Some(part),
            ends: [Some(part), Some(floor)],
        }));
    }
    assert_eq!(kept.len(), 6);
    let all = Keep {
        welds: Welds::None,
        drops_unused: false,
        ..Keep::default()
    };
    let kept = constraints_to_preserve(&world.model, main, &made, all).unwrap();
    assert!(kept.contains(&attachment(idle, None, Some(on_right))));
    assert_eq!(kept.len(), 5);
}
