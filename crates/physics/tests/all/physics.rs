//! The slice's check: a capsule lands and rests on the baseplate, one dropped past the
//! edge keeps falling, and parts follow the DataModel both ways.

use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, CapsuleDesc, Physics, PhysicsWorld, RapierWorld};
use placewright_testkit::places::classes;
use placewright_testkit::tree::{self, position};

use crate::support::steps;

/// The capsule the tests drop: 2 studs across and 5 tall.
const RADIUS: f32 = 1.0;
const HEIGHT: f32 = 5.0;

const CAPSULE: BodyId = BodyId::Free(1);

/// A tree with a `Workspace` and nothing in it.
fn empty() -> (DataModel, InstanceId) {
    let mut model = DataModel::new(classes());
    let workspace = model.create_service("Workspace").unwrap();
    (model, workspace)
}

fn part(
    model: &mut DataModel,
    parent: InstanceId,
    position: [f32; 3],
    size: [f32; 3],
    anchored: bool,
) -> InstanceId {
    let part = model.create("Part").unwrap();
    model
        .set(
            part,
            "CFrame",
            Value::CFrame(CFrame::from_position(position)),
        )
        .unwrap();
    model.set(part, "Size", Value::Vector3(size)).unwrap();
    model.set(part, "Anchored", Value::Bool(anchored)).unwrap();
    model.set_parent(part, Some(parent)).unwrap();
    part
}

/// A tree with the Baseplate's baseplate: 2048 by 16 by 2048, anchored, top at y = 0.
fn baseplate() -> (DataModel, InstanceId, InstanceId) {
    let (mut model, workspace) = empty();
    let plate = part(
        &mut model,
        workspace,
        [0.0, -8.0, 0.0],
        [2048.0, 16.0, 2048.0],
        true,
    );
    (model, workspace, plate)
}

fn capsule_at(physics: &mut Physics, position: [f32; 3]) {
    physics
        .world_mut()
        .set_capsule(CAPSULE, &CapsuleDesc::new(position, RADIUS, HEIGHT));
}

fn capsule_position(physics: &Physics) -> [f32; 3] {
    physics.world().transform(CAPSULE).unwrap().position
}

fn speed(physics: &Physics) -> f32 {
    let [x, y, z] = physics.world().linear_velocity(CAPSULE).unwrap();
    (x * x + y * y + z * z).sqrt()
}

#[test]
fn a_capsule_dropped_above_the_baseplate_lands_and_rests() {
    let (mut model, _, plate) = baseplate();
    let mut physics = Physics::new();
    capsule_at(&mut physics, [0.0, 20.0, 0.0]);

    steps(&mut physics, &mut model, 10);
    assert!(capsule_position(&physics)[1] < 20.0, "it falls");
    assert!(speed(&physics) > 10.0);

    steps(&mut physics, &mut model, 290);
    let [x, y, z] = capsule_position(&physics);
    // Its centre is half its height above the surface, which is at y = 0.
    assert!((y - HEIGHT / 2.0).abs() < 0.05, "rests at y = {y}");
    assert!(x.abs() < 0.01 && z.abs() < 0.01, "drifted to {x}, {z}");
    assert!(
        speed(&physics) < 0.01,
        "still moving at {}",
        speed(&physics)
    );

    let ground = physics.world().ground(CAPSULE, 1.0).expect("on the ground");
    assert_eq!(ground.body, BodyId::Instance(plate));
    assert!(ground.distance < 0.05);
    assert!(ground.normal[1] > 0.99);

    // And it stays there.
    steps(&mut physics, &mut model, 120);
    assert!((capsule_position(&physics)[1] - y).abs() < 0.001);
    assert_eq!(position(&model, plate), [0.0, -8.0, 0.0]);
}

#[test]
fn a_capsule_dropped_past_the_edge_keeps_falling() {
    let (mut model, _, _) = baseplate();
    let mut physics = Physics::new();
    // The baseplate ends at x = 1024.
    capsule_at(&mut physics, [1030.0, 20.0, 0.0]);

    let mut last = 20.0;
    for _ in 0..10 {
        steps(&mut physics, &mut model, 30);
        let y = capsule_position(&physics)[1];
        assert!(y < last - 1.0, "stopped falling at y = {y}");
        last = y;
    }
    // Five seconds of free fall at 196.2 studs/s^2 is about 2450 studs.
    assert!((-2500.0..-2400.0).contains(&last), "fell to y = {last}");
    assert!(physics.world().ground(CAPSULE, 100.0).is_none());
}

#[test]
fn a_capsule_in_the_air_is_not_grounded_until_it_is_near() {
    let (mut model, _, plate) = baseplate();
    let mut physics = Physics::new();
    capsule_at(&mut physics, [0.0, 12.5, 0.0]);
    physics.world_mut().set_gravity(0.0);
    // Gravity is read from the Workspace at each step; hold the capsule still instead.
    model
        .set(
            model.service("Workspace").unwrap(),
            "Gravity",
            Value::Number(0.0),
        )
        .unwrap();
    steps(&mut physics, &mut model, 1);

    assert!(physics.world().ground(CAPSULE, 1.0).is_none());
    let ground = physics.world().ground(CAPSULE, 20.0).unwrap();
    assert_eq!(ground.body, BodyId::Instance(plate));
    assert!((ground.distance - 10.0).abs() < 0.01, "{}", ground.distance);

    let ray = physics
        .world()
        .cast_ray([0.0, 12.5, 0.0], [0.0, -2.0, 0.0], 100.0, Some(CAPSULE))
        .unwrap();
    assert_eq!(ray.body, BodyId::Instance(plate));
    assert!((ray.distance - 12.5).abs() < 0.001);
    assert!(ray.point[1].abs() < 0.001 && ray.normal[1] > 0.99);
    // Without the exception the ray starts inside the capsule.
    let own = physics
        .world()
        .cast_ray([0.0, 12.5, 0.0], [0.0, -1.0, 0.0], 100.0, None)
        .unwrap();
    assert_eq!(own.body, CAPSULE);

    // The same among the parts: the ray's length is its reach.
    let part = physics
        .cast_ray([0.0, 12.5, 0.0], [0.0, -13.0, 0.0], &|_| false)
        .unwrap();
    assert_eq!(part.part, plate);
    assert!((part.distance - 12.5).abs() < 0.001 && part.normal[1] > 0.99);
    assert_eq!(
        physics.cast_ray([0.0, 12.5, 0.0], [0.0, -12.0, 0.0], &|_| false),
        None
    );
    assert_eq!(
        physics.cast_ray([0.0, 12.5, 0.0], [0.0, -13.0, 0.0], &|id| id == plate),
        None
    );
}

#[test]
fn setting_a_velocity_moves_a_resting_capsule() {
    let (mut model, _, _) = baseplate();
    let mut physics = Physics::new();
    capsule_at(&mut physics, [0.0, 3.0, 0.0]);
    steps(&mut physics, &mut model, 240);
    assert!(speed(&physics) < 0.01);

    assert!(physics
        .world_mut()
        .set_linear_velocity(CAPSULE, [0.0, 50.0, 0.0]));
    steps(&mut physics, &mut model, 6);
    assert!(capsule_position(&physics)[1] > 5.0, "it jumped");
    steps(&mut physics, &mut model, 240);
    assert!((capsule_position(&physics)[1] - HEIGHT / 2.0).abs() < 0.05);
}

#[test]
fn an_unanchored_part_falls_and_an_anchored_one_stays() {
    let (mut model, workspace, plate) = baseplate();
    let loose = part(
        &mut model,
        workspace,
        [0.0, 30.0, 0.0],
        [4.0, 2.0, 4.0],
        false,
    );
    let held = part(
        &mut model,
        workspace,
        [20.0, 30.0, 0.0],
        [4.0, 2.0, 4.0],
        true,
    );
    let mut physics = Physics::new();

    steps(&mut physics, &mut model, 10);
    let y = position(&model, loose)[1];
    assert!(y < 30.0, "the CFrame in the tree follows the fall, y = {y}");
    assert!(y > 1.0);

    steps(&mut physics, &mut model, 600);
    let [x, y, z] = position(&model, loose);
    assert!((y - 1.0).abs() < 0.05, "rests on the baseplate, y = {y}");
    // It bounces, and may tumble a little way.
    assert!(x.abs() < 3.0 && z.abs() < 3.0, "ended at {x}, {z}");
    assert!(physics.world().is_asleep(BodyId::Instance(loose)));
    assert_eq!(position(&model, held), [20.0, 30.0, 0.0]);
    assert_eq!(position(&model, plate), [0.0, -8.0, 0.0]);

    // A part at rest is written no more: nothing is queued for it.
    model.take_pending();
    let events = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = events.clone();
    model
        .connect(
            loose,
            placewright_core::Signal::Changed,
            Rc::new(move |_| seen.set(seen.get() + 1)),
        )
        .unwrap();
    steps(&mut physics, &mut model, 30);
    assert!(model.take_pending().is_empty());
    assert_eq!(events.get(), 0);
}

#[test]
fn changes_made_in_the_tree_reach_the_world() {
    let (mut model, workspace, _) = baseplate();
    // A platform well above the baseplate, with the capsule resting on it.
    let platform = part(
        &mut model,
        workspace,
        [0.0, 49.0, 0.0],
        [20.0, 2.0, 20.0],
        true,
    );
    let mut physics = Physics::new();
    capsule_at(&mut physics, [0.0, 54.0, 0.0]);
    steps(&mut physics, &mut model, 240);
    let rest = capsule_position(&physics)[1];
    assert!(
        (rest - (50.0 + HEIGHT / 2.0)).abs() < 0.05,
        "rests at {rest}"
    );

    // CanCollide off: it falls through, to the baseplate.
    model
        .set(platform, "CanCollide", Value::Bool(false))
        .unwrap();
    steps(&mut physics, &mut model, 30);
    assert!(capsule_position(&physics)[1] < 49.0, "fell through");
    steps(&mut physics, &mut model, 300);
    assert!((capsule_position(&physics)[1] - HEIGHT / 2.0).abs() < 0.05);

    // Moved under the capsule and made solid again, by position: it is lifted clear
    // or pushed aside, and either way no longer rests on the baseplate inside it.
    model
        .set(platform, "CanCollide", Value::Bool(true))
        .unwrap();
    model
        .set(platform, "Position", Value::Vector3([40.0, 9.0, 0.0]))
        .unwrap();
    physics
        .world_mut()
        .set_transform(CAPSULE, CFrame::from_position([40.0, 20.0, 0.0]));
    physics.world_mut().set_linear_velocity(CAPSULE, [0.0; 3]);
    steps(&mut physics, &mut model, 300);
    let [x, y, _] = capsule_position(&physics);
    assert!((x - 40.0).abs() < 0.05);
    assert!(
        (y - (10.0 + HEIGHT / 2.0)).abs() < 0.05,
        "on the moved platform, y = {y}"
    );

    // Resized: the top drops by one stud and the capsule follows.
    model
        .set(platform, "Size", Value::Vector3([20.0, 1.0, 20.0]))
        .unwrap();
    model
        .set(platform, "Position", Value::Vector3([40.0, 8.5, 0.0]))
        .unwrap();
    steps(&mut physics, &mut model, 240);
    let y = capsule_position(&physics)[1];
    assert!(
        (y - (9.0 + HEIGHT / 2.0)).abs() < 0.05,
        "followed the resize, y = {y}"
    );

    // Removed from the Workspace: gone from the world.
    model.set_parent(platform, None).unwrap();
    steps(&mut physics, &mut model, 300);
    assert!(!physics.tracks(platform));
    assert!((capsule_position(&physics)[1] - HEIGHT / 2.0).abs() < 0.05);
}

#[test]
fn anchoring_and_moving_a_part_from_the_tree() {
    let (mut model, workspace, _) = baseplate();
    let loose = part(
        &mut model,
        workspace,
        [0.0, 100.0, 0.0],
        [2.0, 2.0, 2.0],
        false,
    );
    let mut physics = Physics::new();
    steps(&mut physics, &mut model, 10);
    assert!(position(&model, loose)[1] < 100.0);

    // A script moves it: it goes on falling from there.
    model
        .set(loose, "Position", Value::Vector3([50.0, 200.0, 0.0]))
        .unwrap();
    steps(&mut physics, &mut model, 1);
    let [x, y, _] = position(&model, loose);
    assert!((x - 50.0).abs() < 0.001);
    assert!(y < 200.0 && y > 190.0, "y = {y}");

    // Anchored in the air: it stops where it is.
    model.set(loose, "Anchored", Value::Bool(true)).unwrap();
    let held = position(&model, loose);
    steps(&mut physics, &mut model, 60);
    assert_eq!(position(&model, loose), held);

    // Released: it falls again and lands.
    model.set(loose, "Anchored", Value::Bool(false)).unwrap();
    steps(&mut physics, &mut model, 600);
    assert!((position(&model, loose)[1] - 1.0).abs() < 0.05);
}

#[test]
fn a_part_that_falls_below_the_destroy_height_is_destroyed() {
    let (mut model, workspace, _) = baseplate();
    let lost = part(
        &mut model,
        workspace,
        [1100.0, 0.0, 0.0],
        [2.0, 2.0, 2.0],
        false,
    );
    let low = part(
        &mut model,
        workspace,
        [0.0, -600.0, 0.0],
        [2.0, 2.0, 2.0],
        true,
    );
    assert_eq!(
        model.get(workspace, "FallenPartsDestroyHeight").unwrap(),
        Value::Number(-500.0)
    );
    assert_eq!(
        model.get(workspace, "Gravity").unwrap(),
        Value::Number(f64::from(196.2_f32))
    );
    let mut physics = Physics::new();

    steps(&mut physics, &mut model, 120);
    assert!(
        !model.is_destroyed(lost).unwrap(),
        "two seconds: about -390"
    );
    steps(&mut physics, &mut model, 60);
    assert!(model.is_destroyed(lost).unwrap());
    assert_eq!(model.parent(lost).unwrap(), None);
    assert!(!physics.tracks(lost));
    assert!(!physics.world().contains(BodyId::Instance(lost)));
    // An anchored part below the height is left alone.
    assert!(!model.is_destroyed(low).unwrap());
    assert!(physics.tracks(low));
}

#[test]
fn gravity_follows_the_workspace() {
    let (mut model, workspace, _) = baseplate();
    let mut physics = Physics::new();
    physics.sync(&model);
    assert_eq!(physics.world().gravity(), 196.2);
    model
        .set(workspace, "Gravity", Value::Number(50.0))
        .unwrap();
    physics.sync(&model);
    assert_eq!(physics.world().gravity(), 50.0);
}

#[test]
fn a_run_is_repeatable() {
    let run = || {
        let (mut model, workspace, _) = baseplate();
        // A turned part, so the landing tumbles.
        let loose = part(
            &mut model,
            workspace,
            [0.0, 30.0, 0.0],
            [4.0, 2.0, 6.0],
            false,
        );
        model
            .set(loose, "Orientation", Value::Vector3([20.0, 30.0, 40.0]))
            .unwrap();
        let mut physics = Physics::new();
        capsule_at(&mut physics, [3.0, 40.0, 0.0]);
        steps(&mut physics, &mut model, 200);
        (
            model.get(loose, "CFrame").unwrap(),
            capsule_position(&physics),
        )
    };
    assert_eq!(run(), run());
}

#[test]
fn the_interface_is_usable_as_a_trait_object() {
    let mut world: Box<dyn PhysicsWorld> = Box::new(RapierWorld::new());
    world.set_capsule(CAPSULE, &CapsuleDesc::new([0.0; 3], RADIUS, HEIGHT));
    assert_eq!(world.len(), 1);
    world.step(1.0 / 240.0);
    assert!(world.linear_velocity(CAPSULE).unwrap()[1] < 0.0);
    assert!(world.remove(CAPSULE));
    assert!(world.is_empty());
}

/// A client's own parts beside its server's: they alone fall, and what the server's word
/// moves takes along what lies on it, without being moved itself.
#[test]
fn a_client_simulates_its_own_parts_and_rides_them_on_the_servers() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let mut part = |at: [f32; 3], size: [f32; 3], held: bool| {
        let part = tree::child(&mut model, "Part", workspace);
        let at = Value::CFrame(CFrame::from_position(at));
        model.set(part, "CFrame", at).unwrap();
        model.set(part, "Size", Value::Vector3(size)).unwrap();
        if held {
            model.hold(part);
        }
        part
    };
    let platform = part([0.0; 3], [10.0, 2.0, 10.0], true);
    let hung = part([30.0, 9.0, 0.0], [2.0; 3], true);
    let rider = part([0.0, 4.0, 0.0], [2.0; 3], false);
    let falls = part([60.0, 0.0, 0.0], [2.0; 3], false);
    let mut physics = Physics::new();
    physics.follow_unanchored();
    physics.simulate_local(|model, id| !model.is_held_by_host(id));
    steps(&mut physics, &mut model, 60);
    assert_eq!(tree::position(&model, hung), [30.0, 9.0, 0.0]);
    assert!((tree::position(&model, rider)[1] - 2.0).abs() < 0.05);
    assert!(tree::position(&model, falls)[1] < -50.0);

    for turn in 1..=120 {
        let x = turn as f32 / 6.0;
        let at = Value::CFrame(CFrame::from_position([x, 0.0, 0.0]));
        model.set(platform, "CFrame", at).unwrap();
        steps(&mut physics, &mut model, 1);
        assert_eq!(tree::position(&model, platform), [x, 0.0, 0.0]);
    }
    let at = tree::position(&model, rider);
    assert!(at[0] > 17.0 && (at[1] - 2.0).abs() < 0.05, "{at:?}");

    // Put elsewhere, it takes nothing along.
    let away = Value::CFrame(CFrame::from_position([500.0, 0.0, 0.0]));
    model.set(platform, "CFrame", away).unwrap();
    steps(&mut physics, &mut model, 60);
    let at = tree::position(&model, rider);
    assert!(at[0] < 40.0 && at[1] < -50.0, "{at:?}");
}
