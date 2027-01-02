//! A world brought up to date by what changed has the bodies of one made of the whole
//! tree, whatever changed.

use std::collections::BTreeSet;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{CapsuleDesc, Physics, PhysicsWorld};
use placewright_testkit::tree;

use crate::support::{steps, DT};

/// Numbers that look random and are the same at every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % sides
    }
}

struct Place {
    model: DataModel,
    parts: Vec<InstanceId>,
    welds: Vec<InstanceId>,
    rods: Vec<InstanceId>,
    pins: Vec<InstanceId>,
    holders: [InstanceId; 2],
}

impl Place {
    fn change(&mut self, dice: &mut Dice) {
        let model = &mut self.model;
        let part = self.parts[dice.roll(self.parts.len())];
        let weld = self.welds[dice.roll(self.welds.len())];
        // Each fails only for what was destroyed, which changes nothing.
        let _ = match dice.roll(15) {
            0 | 1 => {
                let made = model.create("Part").unwrap();
                self.parts.push(made);
                model.set_parent(made, Some(self.holders[0]))
            }
            2 => {
                let class = ["Weld", "Motor6D", "WeldConstraint"][dice.roll(3)];
                let made = model.create(class).unwrap();
                self.welds.push(made);
                model.set_parent(made, Some(part))
            }
            3 | 4 => {
                let end = ["Part0", "Part1"][dice.roll(2)];
                model.set(weld, end, Value::Instance(Some(part)))
            }
            5 => model.set(weld, "Enabled", Value::Bool(dice.roll(2) == 0)),
            6 => model.set(part, "Anchored", Value::Bool(dice.roll(3) == 0)),
            7 => {
                let size = [1.0, 1.0, dice.roll(6) as f32 + 1.0];
                model.set(part, "Size", Value::Vector3(size))
            }
            8 => {
                let holder = [Some(self.holders[1]), None][dice.roll(2)];
                model.set_parent([part, weld][dice.roll(2)], holder)
            }
            9 => {
                let class = ["RodConstraint", "RigidConstraint"][dice.roll(2)];
                let made = model.create(class).unwrap();
                self.rods.push(made);
                let pin = model.create("Attachment").unwrap();
                self.pins.push(pin);
                let _ = model.set_parent(pin, Some(part));
                model.set_parent(made, Some(self.holders[0]))
            }
            13 | 14 => {
                // As a wheel's weld turns at every step.
                let at = CFrame::from_position([dice.roll(9) as f32, 0.0, 0.0]);
                model.set(weld, "C0", Value::CFrame(at))
            }
            10 | 11 if !self.rods.is_empty() => {
                let (rod, pin) = (dice.roll(self.rods.len()), dice.roll(self.pins.len()));
                let (rod, pin) = (self.rods[rod], self.pins[pin]);
                match dice.roll(4) {
                    0 => model.set_parent(pin, Some(part)),
                    end => {
                        let end = ["Attachment0", "Attachment1"][end % 2];
                        model.set(rod, end, Value::Instance(Some(pin)))
                    }
                }
            }
            _ => match dice.roll(3) {
                0 => model.destroy(weld),
                1 => model.destroy(part),
                _ => model.set(part, "Massless", Value::Bool(dice.roll(2) == 0)),
            },
        };
    }
}

#[test]
fn what_is_kept_up_to_date_is_what_is_made_anew() {
    for seed in 1..60 {
        let mut dice = Dice(seed);
        let mut model = tree::model();
        let workspace = model.create_service("Workspace").unwrap();
        let holders = [0, 1].map(|_| tree::child(&mut model, "Model", workspace));
        let parts: Vec<InstanceId> = (0..4)
            .map(|_| tree::child(&mut model, "Part", holders[0]))
            .collect();
        let welds = vec![tree::child(&mut model, "Weld", workspace)];
        for id in Vec::clone(&parts).into_iter().chain(welds.clone()) {
            model.hold(id);
        }
        let mut place = Place {
            model,
            parts,
            welds,
            rods: Vec::new(),
            pins: Vec::new(),
            holders,
        };
        // At every other seed it is a client's, which has what came later of its own.
        let world = || {
            let mut physics = Physics::new();
            if seed % 2 == 0 {
                physics.simulate_local(|model, id| !model.is_held_by_host(id));
            }
            physics
        };
        let mut kept = world();
        for turn in 0..50 {
            for _ in 0..dice.roll(6) {
                place.change(&mut dice);
            }
            let claimed: BTreeSet<InstanceId> = if dice.roll(3) == 0 {
                [place.parts[dice.roll(place.parts.len())]].into()
            } else {
                BTreeSet::new()
            };
            let mut anew = world();
            for physics in [&mut kept, &mut anew] {
                physics.set_claimed(claimed.clone());
                if turn >= 25 {
                    physics.follow_all_but(place.parts.iter().take(3).copied().collect());
                }
                physics.sync(&place.model);
                // What a constraint ties to what is known at the sync after it came.
                physics.sync(&place.model);
            }
            let hung = |physics: &Physics| {
                let hanging = physics.hanging().iter();
                hanging.map(|(_, part, _)| *part).collect::<BTreeSet<_>>()
            };
            assert_eq!(hung(&kept), hung(&anew), "seed {seed}, turn {turn}");
            for part in &place.parts {
                assert_eq!(
                    kept.body_of(*part),
                    anew.body_of(*part),
                    "seed {seed}, turn {turn}, {part:?}"
                );
                assert_eq!(kept.tracks(*part), anew.tracks(*part));
                assert_eq!(kept.is_taken(*part), anew.is_taken(*part));
                let motion = |physics: &Physics| physics.world().motion((*part).into());
                assert_eq!(motion(&kept), motion(&anew), "seed {seed}, turn {turn}");
                let mut joined = [&mut kept, &mut anew].map(|physics| {
                    let root = physics.root_of(&place.model, *part);
                    let mut together = physics.assembly(&place.model, *part)?;
                    assert_eq!(root, Some(together.root), "seed {seed}, turn {turn}");
                    together.members.sort();
                    let held = physics.held(&place.model, [*part]);
                    let roots: BTreeSet<_> = (held.iter())
                        .map(|held| (held.part, held.by.is_none()))
                        .collect();
                    Some((together.root, together.members, roots))
                });
                let anew = joined[1].take();
                assert_eq!(joined[0], anew, "seed {seed}, turn {turn}, {part:?}");
            }
        }
    }
}

/// A felled tree's old trunk is set to touch nothing and goes under another folder at
/// once: the wood that stands in it from then on is not pushed out of it.
#[test]
fn a_part_that_is_set_and_put_under_another_parent_at_once_is_as_it_was_set() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let folders = [(); 2].map(|()| {
        let folder = model.create("Folder").unwrap();
        model.set_parent(folder, Some(workspace)).unwrap();
        folder
    });
    let post = |model: &mut DataModel, at: [f32; 3], folder| {
        let post = model.create("Part").unwrap();
        let at = Value::CFrame(CFrame::from_position(at));
        model.set(post, "CFrame", at).unwrap();
        let size = Value::Vector3([4.0, 40.0, 4.0]);
        model.set(post, "Size", size).unwrap();
        model.set_parent(post, Some(folder)).unwrap();
        post
    };
    let old = post(&mut model, [0.0, 100.0, 0.0], folders[0]);
    model.set(old, "Anchored", Value::Bool(true)).unwrap();
    let mut physics = Physics::new();
    physics.step(&mut model, DT);
    let across = |physics: &Physics, x: f32| {
        let hit = physics.cast_ray([x, 100.0, 50.0], [0.0, 0.0, -100.0], &|_| false);
        hit.map(|hit| hit.part)
    };
    assert_eq!(across(&physics, 0.0), Some(old));

    let new = post(&mut model, [0.5, 100.0, 0.0], folders[1]);
    for name in ["CanCollide", "CanQuery", "CanTouch"] {
        model.set(old, name, Value::Bool(false)).unwrap();
    }
    model.set_parent(old, Some(folders[1])).unwrap();
    steps(&mut physics, &mut model, 30);
    let at = tree::position(&model, new);
    assert!((at[0] - 0.5).abs() < 1e-3 && at[1] < 90.0, "{at:?}");
    assert_eq!(across(&physics, 0.0), None);

    // Moved and put back under the other, it is where it was put.
    model.set(old, "CanQuery", Value::Bool(true)).unwrap();
    let away = Value::CFrame(CFrame::from_position([60.0, 100.0, 0.0]));
    model.set(old, "CFrame", away).unwrap();
    model.set_parent(old, Some(folders[0])).unwrap();
    physics.step(&mut model, DT);
    assert_eq!(across(&physics, 0.0), None);
    assert_eq!(across(&physics, 60.0), Some(old));
}

/// A character's root part leads what it is welded to for as long as it has a body, from
/// the moment it is given one.
#[test]
fn a_claimed_part_leads_from_when_it_is_given_a_body_until_it_loses_it() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let [small, large] = [2.0, 8.0].map(|size| {
        let part = tree::child(&mut model, "Part", workspace);
        let size = Value::Vector3([size; 3]);
        model.set(part, "Size", size).unwrap();
        part
    });
    let weld = tree::child(&mut model, "Weld", workspace);
    for (end, part) in [("Part0", small), ("Part1", large)] {
        model.set(weld, end, Value::Instance(Some(part))).unwrap();
    }
    let mut physics = Physics::new();
    physics.set_claimed([small].into());
    physics.sync(&model);
    let root = |physics: &mut Physics| {
        let together = physics.assembly(&model, small).unwrap();
        assert_eq!(physics.root_of(&model, small), Some(together.root));
        together.root
    };
    assert_eq!(root(&mut physics), large);
    let capsule = CapsuleDesc::new([0.0; 3], 1.0, 5.0);
    physics.world_mut().set_capsule(small.into(), &capsule);
    assert_eq!(root(&mut physics), small);
    physics.world_mut().remove(small.into());
    assert_eq!(root(&mut physics), large);
}
