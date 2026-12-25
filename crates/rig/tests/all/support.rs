//! A tree with the real class data and the default rig standing in it.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::{bundled, joints, Clip, JointPose, Rig};

pub struct Stage {
    pub model: DataModel,
    pub rig: Rig,
    pub character: InstanceId,
    pub posed: joints::Posed,
}

impl Stage {
    /// The default rig under `Workspace`, in its rest pose.
    pub fn new() -> Stage {
        Stage::of(bundled::default_rig().unwrap())
    }

    /// That rig under `Workspace`, in its rest pose.
    pub fn of(rig: Rig) -> Stage {
        let mut model = model();
        let workspace = model.create_service("Workspace").unwrap();
        let character = rig.build(&mut model).unwrap();
        model.set_parent(character, Some(workspace)).unwrap();
        model.take_pending();
        Stage {
            model,
            rig,
            character,
            posed: joints::Posed::default(),
        }
    }

    pub fn part(&self, name: &str) -> InstanceId {
        let found = self.model.find_first_child(self.character, name).unwrap();
        found.unwrap_or_else(|| panic!("the rig has no {name}"))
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
        joints::apply_pose(
            &mut self.model,
            self.character,
            &pose,
            &BTreeMap::new(),
            &mut self.posed,
        );
        joints::assemble(&mut self.model);
    }
}

/// An empty tree with the real class data.
pub fn model() -> DataModel {
    DataModel::new(Rc::new(placewright_classdata::class_db()))
}

/// A new instance with a name, in another.
pub fn child(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

pub fn clip(name: &str) -> Clip {
    let clips = bundled::clips().unwrap();
    let found = clips.into_iter().find(|(id, _)| *id == name);
    found.unwrap_or_else(|| panic!("no clip {name}")).1
}

pub fn close(a: [f32; 3], b: [f32; 3], tolerance: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}
