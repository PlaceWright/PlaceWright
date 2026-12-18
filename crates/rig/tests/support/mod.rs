//! A tree with the real class data and the default rig standing in it.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::{bundled, joints, Clip, JointPose, Rig};

pub struct Stage {
    pub model: DataModel,
    pub rig: Rig,
    pub character: InstanceId,
}

impl Stage {
    /// The default rig under `Workspace`, in its rest pose.
    pub fn new() -> Stage {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let rig = bundled::default_rig().unwrap();
        let character = rig.build(&mut model).unwrap();
        model.set_parent(character, Some(workspace)).unwrap();
        model.take_pending();
        Stage {
            model,
            rig,
            character,
        }
    }

    /// The character's child of that name, or failing that the part of that name
    /// anywhere inside it, such as one of an accessory.
    pub fn part(&self, name: &str) -> InstanceId {
        let model = &self.model;
        let child = model.find_first_child(self.character, name).unwrap();
        let inside = || {
            let all = model.descendants(self.character).unwrap();
            let named = |id: &InstanceId| {
                &*model.name(*id).unwrap() == name && model.is_a(*id, "BasePart").unwrap()
            };
            all.into_iter().find(named)
        };
        child
            .or_else(inside)
            .unwrap_or_else(|| panic!("the rig has no {name}"))
    }

    pub fn cframe(&self, name: &str) -> CFrame {
        match self.model.get(self.part(name), "CFrame").unwrap() {
            Value::CFrame(cframe) => cframe,
            other => panic!("{name}.CFrame is {other:?}"),
        }
    }

    pub fn set_root(&mut self, cframe: CFrame) {
        let root = self.part("HumanoidRootPart");
        self.model
            .set(root, "CFrame", Value::CFrame(cframe))
            .unwrap();
    }

    /// Poses the joints as the clip has them at a time and places the parts.
    pub fn pose(&mut self, clip: &Clip, time: f64) {
        let pose: BTreeMap<Rc<str>, JointPose> =
            clip.pose_at(time).map(|(k, v)| (k.clone(), v)).collect();
        joints::apply_pose(&mut self.model, self.character, &pose);
        joints::assemble(&mut self.model);
    }
}

pub fn clip(name: &str) -> Clip {
    let clips = bundled::clips().unwrap();
    let found = clips.into_iter().find(|(id, _)| *id == name);
    found.unwrap_or_else(|| panic!("no clip {name}")).1
}

pub fn close(a: [f32; 3], b: [f32; 3], tolerance: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}
