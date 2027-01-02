//! A `MeshPart` collides as the mesh its pack holds, by its `CollisionFidelity`.

use crate::support::run;
use placewright_pack::Side;
use placewright_physics::{read_cuts, write_cuts, Fit};
use placewright_simulation::{cut_mesh, MeshFeed};
use placewright_testkit::meshes::{trough, troughs, troughs_with};
use placewright_testworld::{floor, World};

#[test]
fn a_mesh_part_collides_as_its_mesh_by_its_fidelity() {
    // The server's pack holds it too.
    collides(MeshFeed::new(troughs(Side::Server)));
}

#[test]
fn a_mesh_cut_by_the_hosts_runner_collides_the_same() {
    let feed = MeshFeed::new(troughs(Side::Server));
    collides(feed.with_runner(Box::new(|job| job())));
}

#[test]
fn a_mesh_whose_hulls_the_pack_has_collides_the_same_and_one_it_lacks_a_fit_of_is_cut() {
    let of = |fits: &[Fit]| {
        let cuts = cut_mesh(&trough(), fits.iter().copied()).unwrap();
        // Cut again, a mesh comes to the same hulls.
        assert_eq!(cut_mesh(&trough(), fits.iter().copied()), Ok(cuts.clone()));
        let kept = write_cuts(&cuts);
        assert_eq!(read_cuts(&kept), Some(cuts));
        kept
    };
    let all = of(&[Fit::Box, Fit::Hull, Fit::Cut, Fit::Close]);
    let some = of(&[Fit::Box, Fit::Hull]);
    let damaged = all[..40].to_vec();
    for hulls in [all, some, damaged] {
        let feed = MeshFeed::new(troughs_with(Side::Server, Some(hulls)));
        collides(feed.with_runner(Box::new(|job| job())));
    }
}

fn collides(mut feed: MeshFeed) {
    let mut model = placewright_testkit::tree::model();
    floor(&mut model, "Floor");
    for (n, fidelity) in [0, 1, 2, 3].into_iter().enumerate() {
        use placewright_core::value::CFrame;
        use placewright_core::Value;
        let at = CFrame::from_position([n as f32 * 20.0, 4.0, 0.0]);
        let name = format!("Trough{fidelity}");
        let size = [8.0, 8.0, 8.0];
        let part = placewright_testworld::anchored(&mut model, "MeshPart", &name, at, size);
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
