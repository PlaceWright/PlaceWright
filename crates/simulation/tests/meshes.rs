//! A `MeshPart` collides as the mesh its pack holds, by its `CollisionFidelity`.

mod support;

use std::fmt::Write;

use placewright_core::DataModel;
use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_simulation::MeshFeed;
use placewright_testkit::world::{floor, World};
use support::run;

/// A trough four studs each way, open at the top: two walls a stud thick along Z and a
/// floor between them, as a mesh file.
fn trough() -> Vec<u8> {
    let outline = [
        [-2.0, -2.0],
        [2.0, -2.0],
        [2.0, 2.0],
        [1.0, 2.0],
        [1.0, -1.0],
        [-1.0, -1.0],
        [-1.0, 2.0],
        [-2.0, 2.0],
    ];
    let mut faces: Vec<[[f64; 3]; 3]> = Vec::new();
    for (n, [ax, ay]) in outline.iter().enumerate() {
        let [bx, by] = outline[(n + 1) % outline.len()];
        let [a, b] = [[*ax, *ay, 2.0], [bx, by, 2.0]];
        let [c, d] = [[bx, by, -2.0], [*ax, *ay, -2.0]];
        faces.extend([[a, d, c], [a, c, b]]);
    }
    for [a, b, c] in [
        [0, 1, 4],
        [0, 4, 5],
        [1, 2, 3],
        [1, 3, 4],
        [0, 5, 6],
        [0, 6, 7],
    ] {
        let at = |n: usize, z: f64| [outline[n][0], outline[n][1], z];
        faces.push([at(a, 2.0), at(b, 2.0), at(c, 2.0)]);
        faces.push([at(a, -2.0), at(c, -2.0), at(b, -2.0)]);
    }
    let mut text = format!("version 1.01\n{}\n", faces.len());
    for [x, y, z] in faces.iter().flatten() {
        write!(text, "[{x},{y},{z}][0,1,0][0,0,0]").unwrap();
    }
    text.into_bytes()
}

#[test]
fn a_mesh_part_collides_as_its_mesh_by_its_fidelity() {
    let mut pack = PackBuilder::new();
    pack.add("mesh", Kind::Mesh, trough());
    pack.alias("rbxassetid://1", "mesh");
    let pack = pack.build("test", Sides::BOTH).unwrap();
    // The server's pack holds it too.
    let pack = pack.subset(placewright_pack::Side::Server);
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("pack".to_owned()));
    let mut feed = MeshFeed::new(loader);

    let mut model = DataModel::new(std::rc::Rc::new(placewright_classdata::class_db()));
    floor(&mut model, "Floor");
    for (n, fidelity) in [0, 1, 2, 3].into_iter().enumerate() {
        use placewright_core::value::CFrame;
        use placewright_core::Value;
        let at = CFrame::from_position([n as f32 * 20.0, 4.0, 0.0]);
        let name = format!("Trough{fidelity}");
        let size = [8.0, 8.0, 8.0];
        let part = placewright_testkit::world::anchored(&mut model, "MeshPart", &name, at, size);
        let mesh = Value::string("rbxassetid://1");
        model.set_unchecked(part, "MeshId", mesh).unwrap();
        let fidelity = Value::enum_item("CollisionFidelity", fidelity);
        model
            .set_unchecked(part, "CollisionFidelity", fidelity)
            .unwrap();
    }
    let world = World::over(model);
    let physics = placewright_simulation::attach(&world.runtime, |_, _| true);
    world.runtime.step(1.0 / 60.0);
    let down = r#"
        local function height(name)
            local at = workspace[name].Position + Vector3.new(0, 20, 0)
            return workspace:Raycast(at, Vector3.new(0, -50, 0)).Position.Y
        end
    "#;
    run(
        &world,
        &format!("{down} near('a box until it comes', height('Trough0'), 8)"),
        0,
    );
    for now in 0..20 {
        assert_eq!(
            feed.run(&world.model.borrow(), &physics, f64::from(now)),
            None
        );
    }
    assert_eq!(feed.pending(), 0);
    run(
        &world,
        &format!(
            "{down}{}",
            r#"
        -- Default and precise are hollow, a hull and a box are not.
        near("default", height("Trough0"), 2, 0.3)
        near("hull", height("Trough1"), 8, 0.05)
        near("box", height("Trough2"), 8)
        near("precise", height("Trough3"), 2, 0.3)
        local ball = part { Size = Vector3.one * 3, Position = Vector3.new(0, 12, 0) }
        task.wait(1.5)
        near("lies in it", ball.Position.Y, 3.5, 0.4)
        print("done")
        "#
        ),
        120,
    );
    assert_eq!(world.printed(), ["done"]);
}
