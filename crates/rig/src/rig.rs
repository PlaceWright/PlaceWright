//! A rig as data: its parts in the rest pose and the joints between them, and how it
//! is built into a tree.
//!
//! The format is text. The first line is `placewright-rig 1`; `#` starts a comment.
//!
//! ```text
//! name DefaultRig
//! hip-height 2
//! root HumanoidRootPart
//! part <Name> size <x y z> at <x y z> color <r g b> [transparency <t>] [shape head | bevel] [in <Accessory>]
//! joint <Name> <parent part> <child part> at <x y z>
//! weld <Name> <parent part> <child part>
//! image <Name> <part> <face> <content name>
//! ```
//!
//! Positions are in studs in the rest pose: the rig stands upright on Y = 0, centred on
//! the origin, facing -Z. A part's `at` is its centre and a joint's `at` is its pivot,
//! so a joint's `C0` is the pivot seen from the parent part's centre and its `C1` the
//! pivot seen from the child's. Colours are 0 to 255. No part is turned in the rest
//! pose.
//!
//! `shape head` draws a part as a head, rounded, instead of a box, and `shape bevel`
//! as a box with bevelled edges. `in` puts a part
//! inside an `Accessory` of that name instead of the model itself. A `weld` holds a
//! part to another rigidly, where the rest pose has it; no animation moves it. An
//! `image` is a `Decal` on one face of a part: `Right`, `Top`, `Back`, `Left`,
//! `Bottom` or `Front`.

use std::collections::BTreeSet;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

use crate::text::{self, error, ParseError};

/// One box of a rig.
#[derive(Clone, Debug, PartialEq)]
pub struct RigPart {
    /// The part's `Name`.
    pub name: String,
    /// Its `Size`, in studs.
    pub size: [f32; 3],
    /// Its centre in the rest pose.
    pub position: [f32; 3],
    /// Its `Color`, each channel 0 to 1.
    pub color: [f32; 3],
    /// Its `Transparency`.
    pub transparency: f32,
    /// What it is drawn as.
    pub shape: RigShape,
    /// The name of the `Accessory` it is inside, if it is not the model's own.
    pub accessory: Option<String>,
}

/// What a part of a rig is drawn as. Any but a block is a `SpecialMesh` in the part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RigShape {
    /// A plain box.
    #[default]
    Block,
    /// A head: a `SpecialMesh` whose `MeshType` is `Head`.
    Head,
    /// A box with bevelled edges: a `SpecialMesh` whose `MeshType` is `Torso`.
    Bevel,
}

impl RigShape {
    /// The item of the `MeshType` enum that draws the shape, if a mesh does.
    pub fn mesh_type(self) -> Option<&'static str> {
        match self {
            RigShape::Block => None,
            RigShape::Head => Some("Head"),
            RigShape::Bevel => Some("Torso"),
        }
    }
}

/// One weld of a rig: a part held rigidly to another. It becomes a `Weld` inside the
/// child part.
#[derive(Clone, Debug, PartialEq)]
pub struct RigWeld {
    /// The weld's `Name`.
    pub name: String,
    /// The name of the part it hangs from: `Part0`.
    pub parent: String,
    /// The name of the part it holds: `Part1`.
    pub child: String,
}

/// One image of a rig. It becomes a `Decal` inside its part.
#[derive(Clone, Debug, PartialEq)]
pub struct RigImage {
    /// The decal's `Name`.
    pub name: String,
    /// The name of the part it is on.
    pub part: String,
    /// The face it is on: the name of an item of the `NormalId` enum.
    pub face: String,
    /// The content name of the image.
    pub content: String,
}

/// One joint of a rig. It becomes a `Motor6D` inside the child part.
#[derive(Clone, Debug, PartialEq)]
pub struct RigJoint {
    /// The joint's `Name`.
    pub name: String,
    /// The name of the part it hangs from: `Part0`.
    pub parent: String,
    /// The name of the part it moves: `Part1`.
    pub child: String,
    /// Where it turns, in the rest pose.
    pub pivot: [f32; 3],
}

/// A rig: parts joined into one tree under a root part.
#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    /// The `Name` of the model it builds.
    pub name: String,
    /// The `HipHeight` of its `Humanoid`: how far the underside of the root part is
    /// above the soles.
    pub hip_height: f32,
    /// The name of the root part, which the model names as its `PrimaryPart`.
    pub root: String,
    /// The parts, in file order.
    pub parts: Vec<RigPart>,
    /// The joints, in file order. A parent's joint comes before its children's.
    pub joints: Vec<RigJoint>,
    /// The welds, in file order.
    pub welds: Vec<RigWeld>,
    /// The images, in file order.
    pub images: Vec<RigImage>,
}

/// The faces an image can be on, as the `NormalId` enum names them.
const FACES: [&str; 6] = ["Right", "Top", "Back", "Left", "Bottom", "Front"];

fn narrow(v: [f64; 3]) -> [f32; 3] {
    v.map(|n| n as f32)
}

fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl Rig {
    /// Reads a rig from its text.
    pub fn parse(source: &str) -> Result<Rig, ParseError> {
        let mut lines = text::lines(source);
        text::header(&mut lines, "placewright-rig")?;
        let mut rig = Rig {
            name: "Rig".to_owned(),
            hip_height: 0.0,
            root: String::new(),
            parts: Vec::new(),
            joints: Vec::new(),
            welds: Vec::new(),
            images: Vec::new(),
        };
        for mut words in lines {
            let line = words.line;
            match words.word("a statement")? {
                "name" => rig.name = words.word("a name")?.to_owned(),
                "hip-height" => rig.hip_height = words.number("a height")? as f32,
                "root" => rig.root = words.word("a part name")?.to_owned(),
                "part" => {
                    let name = words.word("a part name")?.to_owned();
                    if rig.part(&name).is_some() {
                        return error(line, format!("part `{name}` is given twice"));
                    }
                    let mut part = RigPart {
                        name,
                        size: [1.0; 3],
                        position: [0.0; 3],
                        color: [0.64; 3],
                        transparency: 0.0,
                        shape: RigShape::Block,
                        accessory: None,
                    };
                    while let Some(key) = words.peek() {
                        words.word("a key")?;
                        match key {
                            "size" => part.size = narrow(words.vector("a size")?),
                            "at" => part.position = narrow(words.vector("a position")?),
                            "color" => {
                                part.color = narrow(words.vector("a colour")?).map(|n| n / 255.0);
                            }
                            "transparency" => {
                                part.transparency = words.number("a transparency")? as f32;
                            }
                            "shape" => match words.word("a shape")? {
                                "head" => part.shape = RigShape::Head,
                                "bevel" => part.shape = RigShape::Bevel,
                                "block" => part.shape = RigShape::Block,
                                other => return error(line, format!("unknown shape `{other}`")),
                            },
                            "in" => part.accessory = Some(words.word("a name")?.to_owned()),
                            other => return error(line, format!("unknown key `{other}`")),
                        }
                    }
                    rig.parts.push(part);
                    continue;
                }
                "joint" => {
                    let name = words.word("a joint name")?.to_owned();
                    let parent = words.word("the parent part")?.to_owned();
                    let child = words.word("the child part")?.to_owned();
                    if words.word("`at`")? != "at" {
                        return error(line, "`at` expected");
                    }
                    rig.joints.push(RigJoint {
                        name,
                        parent,
                        child,
                        pivot: narrow(words.vector("a position")?),
                    });
                }
                "weld" => rig.welds.push(RigWeld {
                    name: words.word("a weld name")?.to_owned(),
                    parent: words.word("the parent part")?.to_owned(),
                    child: words.word("the child part")?.to_owned(),
                }),
                "image" => {
                    let name = words.word("an image name")?.to_owned();
                    let part = words.word("a part name")?.to_owned();
                    let face = words.word("a face")?.to_owned();
                    if !FACES.contains(&face.as_str()) {
                        return error(line, format!("unknown face `{face}`"));
                    }
                    let content = words.word("a content name")?.to_owned();
                    rig.images.push(RigImage {
                        name,
                        part,
                        face,
                        content,
                    });
                }
                other => return error(line, format!("unknown statement `{other}`")),
            }
            words.end()?;
        }
        rig.check()?;
        Ok(rig)
    }

    /// Checks that the joints and then the welds make one tree that reaches every
    /// part from the root, and that every image is on a part.
    fn check(&self) -> Result<(), ParseError> {
        if self.part(&self.root).is_none() {
            return error(0, format!("the root part `{}` is not a part", self.root));
        }
        let mut reached: BTreeSet<&str> = BTreeSet::from([self.root.as_str()]);
        let joints = self
            .joints
            .iter()
            .map(|joint| ("joint", &joint.name, &joint.parent, &joint.child));
        let welds = self
            .welds
            .iter()
            .map(|weld| ("weld", &weld.name, &weld.parent, &weld.child));
        for (kind, name, parent, child) in joints.chain(welds) {
            for part in [parent, child] {
                if self.part(part).is_none() {
                    return error(0, format!("{kind} `{name}` names no part `{part}`"));
                }
            }
            if !reached.contains(parent.as_str()) {
                let message =
                    format!("{kind} `{name}` comes before the joint that holds `{parent}`");
                return error(0, message);
            }
            if !reached.insert(child) {
                return error(0, format!("part `{child}` is held twice"));
            }
        }
        for image in &self.images {
            if self.part(&image.part).is_none() {
                let message = format!("image `{}` names no part `{}`", image.name, image.part);
                return error(0, message);
            }
        }
        match self
            .parts
            .iter()
            .find(|p| !reached.contains(p.name.as_str()))
        {
            Some(loose) => error(0, format!("part `{}` is held by no joint", loose.name)),
            None => Ok(()),
        }
    }

    /// The part of that name.
    pub fn part(&self, name: &str) -> Option<&RigPart> {
        self.parts.iter().find(|part| part.name == name)
    }

    /// The joint that moves the part of that name.
    pub fn joint_of(&self, child: &str) -> Option<&RigJoint> {
        self.joints.iter().find(|joint| joint.child == child)
    }

    /// A joint's `C0`: its pivot seen from the centre of its parent part.
    pub fn c0(&self, joint: &RigJoint) -> CFrame {
        let parent = self.part(&joint.parent).map(|part| part.position);
        CFrame::from_position(minus(joint.pivot, parent.unwrap_or_default()))
    }

    /// A joint's `C1`: its pivot seen from the centre of its child part.
    pub fn c1(&self, joint: &RigJoint) -> CFrame {
        let child = self.part(&joint.child).map(|part| part.position);
        CFrame::from_position(minus(joint.pivot, child.unwrap_or_default()))
    }

    /// The lowest point of any part in the rest pose: where the soles are.
    pub fn lowest(&self) -> f32 {
        let bottom = |part: &RigPart| part.position[1] - part.size[1] / 2.0;
        self.parts.iter().map(bottom).fold(f32::INFINITY, f32::min)
    }

    /// The highest point of any part other than the root in the rest pose.
    pub fn highest(&self) -> f32 {
        let top = |part: &RigPart| part.position[1] + part.size[1] / 2.0;
        let visible = self.parts.iter().filter(|part| part.name != self.root);
        visible.map(top).fold(f32::NEG_INFINITY, f32::max)
    }

    /// Builds the rig into the tree as a `Model` with no parent, and returns it.
    ///
    /// The model holds a `Humanoid` with the rig's `HipHeight` and an `Animator`, and
    /// one `Part` of smooth plastic for each part, in the rest pose with the soles on
    /// Y = 0. Each joint is a `Motor6D` and each weld a `Weld` inside its child part,
    /// and each image a `Decal` inside its part. A part drawn as a head or with
    /// bevelled edges holds a `SpecialMesh` whose `MeshType` is `Head` or `Torso`. A
    /// part of an accessory is inside an
    /// `Accessory` of that name. The root part is the model's `PrimaryPart`. No part
    /// collides and every part but the root is massless: the character's body in the
    /// physics world is the character controller's, not the rig's.
    pub fn build(&self, model: &mut DataModel) -> Result<InstanceId, Error> {
        let character = model.create("Model")?;
        model.set(character, "Name", Value::string(self.name.as_str()))?;

        let humanoid = model.create("Humanoid")?;
        model.set(humanoid, "HipHeight", Value::Number(self.hip_height.into()))?;
        if let Some(r15) = model.class_db().enum_item("HumanoidRigType", "R15") {
            let item = Value::enum_item("HumanoidRigType", r15.value);
            model.set(humanoid, "RigType", item)?;
        }
        let animator = model.create("Animator")?;
        model.set_parent(animator, Some(humanoid))?;

        let mut parts = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            let is_root = part.name == self.root;
            let id = model.create("Part")?;
            model.set(id, "Name", Value::string(part.name.as_str()))?;
            model.set(id, "Size", Value::Vector3(part.size))?;
            model.set(id, "Color", Value::Color3(part.color))?;
            model.set(id, "Transparency", Value::Number(part.transparency.into()))?;
            let cframe = CFrame::from_position(part.position);
            model.set(id, "CFrame", Value::CFrame(cframe))?;
            model.set(id, "CanCollide", Value::Bool(false))?;
            // A new part has studs on top and inlets beneath; a body has neither.
            for face in ["TopSurface", "BottomSurface"] {
                model.set(id, face, Value::enum_item("SurfaceType", 0))?;
            }
            model.set(id, "Massless", Value::Bool(!is_root))?;
            if let Some(smooth) = model.class_db().enum_item("Material", "SmoothPlastic") {
                model.set(id, "Material", Value::enum_item("Material", smooth.value))?;
            }
            if let Some(mesh_type) = part.shape.mesh_type() {
                let mesh = model.create("SpecialMesh")?;
                model.set(mesh, "Name", Value::string("Mesh"))?;
                if let Some(item) = model.class_db().enum_item("MeshType", mesh_type) {
                    model.set(mesh, "MeshType", Value::enum_item("MeshType", item.value))?;
                }
                model.set_parent(mesh, Some(id))?;
            }
            parts.push(id);
        }
        let named = |name: &str| {
            let index = self.parts.iter().position(|part| part.name == name);
            Value::Instance(index.map(|index| parts[index]))
        };
        for joint in &self.joints {
            let Value::Instance(Some(child)) = named(&joint.child) else {
                continue;
            };
            let id = model.create("Motor6D")?;
            model.set(id, "Name", Value::string(joint.name.as_str()))?;
            model.set(id, "C0", Value::CFrame(self.c0(joint)))?;
            model.set(id, "C1", Value::CFrame(self.c1(joint)))?;
            model.set(id, "Part0", named(&joint.parent))?;
            model.set(id, "Part1", named(&joint.child))?;
            model.set_parent(id, Some(child))?;
        }
        for weld in &self.welds {
            let Value::Instance(Some(child)) = named(&weld.child) else {
                continue;
            };
            let (from, to) = (self.part(&weld.parent), self.part(&weld.child));
            let from = from.map(|part| part.position).unwrap_or_default();
            let to = to.map(|part| part.position).unwrap_or_default();
            let id = model.create("Weld")?;
            model.set(id, "Name", Value::string(weld.name.as_str()))?;
            let c0 = CFrame::from_position(minus(to, from));
            model.set(id, "C0", Value::CFrame(c0))?;
            model.set(id, "Part0", named(&weld.parent))?;
            model.set(id, "Part1", named(&weld.child))?;
            model.set_parent(id, Some(child))?;
        }
        for image in &self.images {
            let Value::Instance(Some(part)) = named(&image.part) else {
                continue;
            };
            let id = model.create("Decal")?;
            model.set(id, "Name", Value::string(image.name.as_str()))?;
            if let Some(face) = model.class_db().enum_item("NormalId", image.face.as_str()) {
                model.set(id, "Face", Value::enum_item("NormalId", face.value))?;
            }
            let content = Value::Content(Some(image.content.as_str().into()));
            model.set(id, "TextureContent", content)?;
            model.set_parent(id, Some(part))?;
        }
        // The root first, then the rest in file order, then the accessories, then the
        // Humanoid.
        let mut accessories: Vec<(&str, InstanceId)> = Vec::new();
        for (part, id) in self.parts.iter().zip(&parts) {
            let Some(name) = part.accessory.as_deref() else {
                model.set_parent(*id, Some(character))?;
                continue;
            };
            let inside = match accessories.iter().find(|(known, _)| *known == name) {
                Some((_, accessory)) => *accessory,
                None => {
                    let accessory = model.create("Accessory")?;
                    model.set(accessory, "Name", Value::string(name))?;
                    accessories.push((name, accessory));
                    accessory
                }
            };
            model.set_parent(*id, Some(inside))?;
        }
        for (_, accessory) in &accessories {
            model.set_parent(*accessory, Some(character))?;
        }
        model.set_parent(humanoid, Some(character))?;
        model.set(character, "PrimaryPart", named(&self.root))?;
        Ok(character)
    }
}
