//! The blocks of a world, kept from picture to picture: only those of parts that changed,
//! or that something they are drawn by changed, are read again. The tree's journal says
//! which.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::humanoid::ROOT_VELOCITY;
use placewright_core::streaming::Distant;
use placewright_core::{material, DataModel, Follower, InstanceId, TreeChange};
use placewright_render::{Block, Blocks, Highlight};
use rustc_hash::FxHashMap;

use crate::parts::changing::Changing;
use crate::parts::highlights::Highlights;
use crate::parts::jointed::Jointed;
use crate::parts::look::{self, Variants};
use crate::parts::models::{Bones, Skeleton};
use crate::parts::worn::Worn;
use crate::parts::{clothing, constraints};
use crate::{block, force_field, stand_in, transform, Lies};

/// What a simulation writes of a part that no picture shows.
const UNSEEN: [&str; 2] = [ROOT_VELOCITY, "AssemblyAngularVelocity"];

/// What a part may hold that its block shows nothing of, whatever is set of it. What joints hold
/// is followed by [`Jointed`].
const APART: [&str; 9] = [
    "ParticleEmitter",
    "Beam",
    "Trail",
    "Light",
    "Sound",
    "JointInstance",
    "Constraint",
    "ValueBase",
    "LuaSourceContainer",
];

#[derive(Default)]
pub(crate) struct Kept {
    follower: Option<Follower>,
    workspace: Option<InstanceId>,
    /// A block for each of `ids`, then what the last picture had beside them.
    blocks: Blocks,
    /// What those were a picture ago, to go on from while the last is still being drawn.
    spare: Blocks,
    ids: Vec<InstanceId>,
    lies: Vec<Lies>,
    at: FxHashMap<InstanceId, usize>,
    /// What is drawn by each instance that was changed and is no part, while nothing is moved
    /// in the tree or named otherwise.
    owners: FxHashMap<InstanceId, Owner>,
    moves: Option<u64>,
    /// The pins of the parts that have any.
    pins: BTreeMap<InstanceId, Vec<Block>>,
    /// The `ForceField`s, and the constraints and attachments that are to be seen.
    fields: BTreeSet<InstanceId>,
    drawn: BTreeSet<InstanceId>,
    /// The parts drawn by where others are, which are read for every picture, and the
    /// revision of what is worn that they are of.
    fitted: BTreeSet<InstanceId>,
    fits: Option<u64>,
    /// The limbs that show what they last did until their new clothes have come, and the
    /// revision of those that came.
    held: BTreeSet<InstanceId>,
    came: u64,
    /// The parts that others bend, and the revision of the joints they are of.
    jointed: BTreeSet<InstanceId>,
    joints: Option<u64>,
    /// The parts that the bones in others bend, and the revision of the loans they are of.
    borrowers: BTreeSet<InstanceId>,
    loans: Option<u64>,
    /// The bones of the parts that theirs have bent.
    skeletons: FxHashMap<InstanceId, Skeleton>,
}

/// What an instance is drawn by, or has a part in.
#[derive(Clone, Copy, Debug)]
enum Owner {
    None,
    /// The part it is in, and whether it is a bone that bends that.
    Part(InstanceId, bool),
    /// A part and the other limbs of what it is in.
    Limb(InstanceId, Option<InstanceId>),
    /// The limbs of a character.
    Wearer(InstanceId),
    /// Every part.
    All,
}

/// What is to be read again.
#[derive(Default)]
struct Dirty {
    parts: BTreeSet<InstanceId>,
    /// Parts that moved, or that one that bends them did, and no more.
    moved: BTreeSet<InstanceId>,
    /// Parts whose own bones moved, and no more.
    bent: BTreeSet<InstanceId>,
    /// The characters whose limbs are.
    wearers: BTreeSet<InstanceId>,
    all: bool,
}

impl Dirty {
    fn take(&mut self, owner: Owner) {
        match owner {
            Owner::None => {}
            Owner::Part(part, _) => {
                self.parts.insert(part);
            }
            Owner::Limb(part, wearer) => {
                self.parts.insert(part);
                self.wearers.extend(wearer);
            }
            Owner::Wearer(wearer) => {
                self.wearers.insert(wearer);
            }
            Owner::All => self.all = true,
        }
    }
}

/// Whether how the limbs of a character look may go by the instance: what it wears and
/// its limbs themselves. One that is gone may have been one.
fn is_worn(model: &DataModel, id: InstanceId) -> bool {
    const WORN: [&str; 5] = [
        "Shirt",
        "Pants",
        "ShirtGraphic",
        "CharacterMesh",
        "Humanoid",
    ];
    let Ok(class) = model.class_name(id) else {
        return true;
    };
    WORN.contains(&&*class) || model.name(id).is_ok_and(|name| clothing::is_limb(&name))
}

/// The blocks and the highlights of the world as it now is, going on from the last time
/// this was asked of the tree. What is given may be held until this has been asked once more:
/// no more is then copied than changed.
pub fn kept_blocks(model: &DataModel) -> (Blocks, Vec<Highlight>) {
    let Some(kept) = model.attached::<RefCell<Kept>>(model.root()).ok() else {
        return Default::default();
    };
    let kept = &mut *kept.borrow_mut();
    let changes = match kept.follower {
        Some(follower) => model.changes_for(follower),
        None => {
            kept.follower = Some(model.follow());
            None
        }
    };
    kept.read(model, changes)
}

/// The block of a part as it was in the last picture of [`kept_blocks`], if it was in it.
pub fn kept_block(model: &DataModel, id: InstanceId) -> Option<Block> {
    let kept = model.attached::<RefCell<Kept>>(model.root()).ok()?;
    let kept = kept.borrow();
    let at = *kept.at.get(&id)?;
    kept.blocks.get(at).cloned()
}

impl Kept {
    /// Reads what changed, or everything where that is not known.
    pub(crate) fn read(
        &mut self,
        model: &DataModel,
        changes: Option<Vec<TreeChange>>,
    ) -> (Blocks, Vec<Highlight>) {
        let workspace = model.service("Workspace");
        let worn = Worn::of(model);
        worn.refresh(model);
        let jointed = Jointed::of(model);
        jointed.refresh(model);
        let changes = changes.filter(|_| workspace == self.workspace);
        let known = changes.is_some();
        self.workspace = workspace;
        let mut blocks = std::mem::take(&mut self.blocks).to_change(&mut self.spare);
        let all = &mut blocks;
        let tail = all.split_off(self.ids.len());

        if self.moves != Some(model.moves()) {
            self.moves = Some(model.moves());
            self.owners.clear();
        }
        let mut dirty = Dirty::default();
        for change in changes.into_iter().flatten() {
            if let TreeChange::Property { id, property } = &change {
                // It bends those beside it.
                if &**property == "CFrame" {
                    dirty.moved.extend(jointed.beside(*id));
                }
            }
            self.sort(model, change, &mut dirty, all);
        }
        let mut parts: Vec<InstanceId> = Vec::new();
        if !known {
            *self = Kept {
                follower: self.follower,
                workspace,
                moves: self.moves,
                ..Kept::default()
            };
            all.clear();
            let below = workspace.map(|top| model.descendants(top).unwrap_or_default());
            for id in below.into_iter().flatten() {
                self.note(model, id);
                if model.is_a(id, "BasePart") == Ok(true) {
                    parts.push(id);
                }
            }
        } else if dirty.all {
            parts.extend(&self.ids);
        }
        for wearer in dirty.wearers {
            let limbs = model.children(wearer).unwrap_or_default().into_iter();
            dirty.parts.extend(limbs.filter(|limb| {
                let name = model.name(*limb).unwrap_or_default();
                clothing::is_limb(&name)
            }));
        }
        if self.fits != Some(worn.revision()) {
            self.fits = Some(worn.revision());
            dirty.parts.append(&mut self.fitted);
            self.fitted = worn.fitted(model);
        }
        dirty.parts.extend(&self.fitted);
        let changing = Changing::of(model);
        if self.came != changing.revision() {
            self.came = changing.revision();
            dirty.parts.append(&mut self.held);
        }
        if self.joints != Some(jointed.revision()) {
            self.joints = Some(jointed.revision());
            dirty.parts.append(&mut self.jointed);
            self.jointed = jointed.parts().into_iter().collect();
            dirty.parts.extend(&self.jointed);
        }
        if self.loans != Some(jointed.lent.revision()) {
            self.loans = Some(jointed.lent.revision());
            dirty.parts.append(&mut self.borrowers);
            self.borrowers = jointed.lent.parts().into_iter().collect();
            dirty.parts.extend(&self.borrowers);
        }
        if !self.borrowers.is_empty() {
            // Bones bend whatever they are lent to, by where that is from the part they are in.
            let to = |parts: &BTreeSet<InstanceId>| -> Vec<InstanceId> {
                parts.iter().flat_map(|id| jointed.lent.to(*id)).collect()
            };
            let [read, bent, moved] = [&dirty.parts, &dirty.bent, &dirty.moved].map(to);
            dirty.parts.extend(read);
            let own = dirty.moved.intersection(&self.borrowers).copied();
            dirty.bent.extend(bent.into_iter().chain(moved).chain(own));
        }
        let mut poses = FxHashMap::default();
        for id in dirty.moved.union(&dirty.bent) {
            // A pin goes where its part does.
            if dirty.parts.contains(id) || self.pins.contains_key(id) {
                dirty.parts.insert(*id);
            } else if known && !dirty.all {
                let bent = dirty.bent.contains(id);
                self.bend(model, *id, bent, &jointed, &mut poses, all);
            }
        }
        parts.extend(dirty.parts);

        let variants = Variants::default();
        for id in parts {
            let inside = workspace.is_some_and(|top| model.is_descendant_of(id, top) == Ok(true));
            let made = if inside {
                block(model, id, &variants, &worn, &jointed)
            } else {
                None
            };
            self.held.remove(&id);
            let Some((mut made, lies)) = made else {
                self.remove(id, all);
                continue;
            };
            let last = self.at.get(&id).map(|at| &all[*at]);
            if last.is_some_and(|last| changing.hold(&mut made, last)) {
                self.held.insert(id);
            }
            let mut pins = Vec::new();
            look::pins(model, id, &made, &mut pins);
            if pins.is_empty() {
                self.pins.remove(&id);
            } else {
                self.pins.insert(id, pins);
            }
            match self.at.get(&id) {
                Some(at) => {
                    self.lies[*at] = lies;
                    all.set(*at, made);
                }
                None => {
                    self.at.insert(id, all.len());
                    self.ids.push(id);
                    self.lies.push(lies);
                    all.push(made);
                }
            }
        }

        let highlights = Highlights::read(model).marking(model, &self.at);
        let mut more: Vec<Block> = self.pins.values().flatten().cloned().collect();
        for id in &self.fitted {
            if let Some(at) = self.at.get(id) {
                let laid = look::laid(model, *id, &all[*at], &worn);
                more.extend(laid);
            }
        }
        more.extend(self.fields.iter().filter_map(|id| force_field(model, *id)));
        if let Some(Ok(distant)) = workspace.map(|top| model.attached::<Distant>(top)) {
            more.extend(distant.0.borrow().iter().map(stand_in));
        }
        for id in &self.drawn {
            constraints::draw(model, *id, &mut more);
        }
        all.extend_as(&tail, more);
        self.blocks = blocks.clone();
        (blocks, highlights)
    }

    /// Moves the block of a part to where that is, and bends its mesh as what bends it is: as
    /// reading the part again would, where nothing else of it changed. Its own bones are looked at
    /// if they are `bent`.
    fn bend(
        &mut self,
        model: &DataModel,
        id: InstanceId,
        bent: bool,
        jointed: &Jointed,
        poses: &mut FxHashMap<InstanceId, Rc<Bones>>,
        all: &mut Blocks,
    ) {
        let (Some(at), Some(part)) = (self.at.get(&id), transform(model, id)) else {
            return;
        };
        let lies = &self.lies[*at];
        let limbs = lies.bends.then(|| jointed.moved(model, id, lies.has_bones));
        let skeletons = &mut self.skeletons;
        // Those in a part are read once for a picture, however many they bend.
        let mut skeleton = |id: InstanceId| {
            let read = || {
                let skeleton = Skeleton::of(model, id, skeletons.remove(&id));
                let pose = skeleton.pose(model);
                skeletons.insert(id, skeleton);
                Rc::new(pose)
            };
            Rc::clone(poses.entry(id).or_insert_with(read))
        };
        let pose = (bent && lies.bends).then(|| {
            let mut pose = Bones::clone(&skeleton(id));
            jointed.lent.add(model, id, &mut pose, &mut skeleton);
            pose
        });
        all.bend(*at, lies.on(part), pose, limbs);
    }

    /// Finds what one change is to have read again.
    fn sort(&mut self, model: &DataModel, change: TreeChange, dirty: &mut Dirty, all: &mut Blocks) {
        match change {
            TreeChange::Property { id, property } => {
                if UNSEEN.contains(&&*property) {
                    return;
                }
                if &*property == "Name" {
                    self.owners.clear();
                }
                if self.at.contains_key(&id) {
                    if &*property == "CFrame" {
                        dirty.moved.insert(id);
                        return;
                    }
                    dirty.parts.insert(id);
                    // How its image is cut goes by the limb's other parts.
                    if matches!(&*property, "Size" | "Name") {
                        dirty.wearers.extend(model.parent(id).ok().flatten());
                    }
                    return;
                }
                let inside = |top| model.is_descendant_of(id, top) == Ok(true);
                if &*property == "Visible" && self.workspace.is_some_and(inside) {
                    self.note(model, id);
                }
                let owner = match self.owners.get(&id) {
                    Some(owner) => *owner,
                    None => {
                        let apart = APART.iter().any(|class| model.is_a(id, class) == Ok(true));
                        let owner = if apart {
                            Owner::None
                        } else {
                            self.owner(model, Some(id), is_worn(model, id))
                        };
                        self.owners.insert(id, owner);
                        owner
                    }
                };
                match owner {
                    Owner::Part(part, true) if matches!(&*property, "Transform" | "CFrame") => {
                        dirty.bent.insert(part);
                    }
                    owner => dirty.take(owner),
                }
            }
            TreeChange::Parent { id, from } => {
                let worn = is_worn(model, id);
                dirty.take(self.owner(model, from, worn));
                if !model.contains(id) {
                    self.forget(id, all);
                    return;
                }
                let inside = (self.workspace)
                    .is_some_and(|workspace| model.is_descendant_of(id, workspace) == Ok(true));
                let below = model.descendants(id).unwrap_or_default();
                for one in std::iter::once(id).chain(below) {
                    if !inside {
                        self.forget(one, all);
                    } else if model.is_a(one, "BasePart") == Ok(true) {
                        dirty.parts.insert(one);
                    } else {
                        self.note(model, one);
                    }
                }
                dirty.take(self.owner(model, Some(id), worn));
                let decides = |class: std::rc::Rc<str>| &*class == "MaterialVariant";
                dirty.all |= model.class_name(id).is_ok_and(decides);
            }
        }
    }

    /// What an instance is drawn by: the part it is in, or the limbs of the character it is on,
    /// if it is `worn`.
    fn owner(&self, model: &DataModel, id: Option<InstanceId>, worn: bool) -> Owner {
        let mut next = id;
        // Whether it is a bone, and in nothing but bones up to what it is in.
        let mut bones = None;
        while let Some(id) = next {
            if Some(id) == self.workspace {
                return Owner::None;
            }
            let Ok(class) = model.class_name(id) else {
                return Owner::None;
            };
            if self.at.contains_key(&id) || model.is_a(id, "BasePart") == Ok(true) {
                return if worn {
                    Owner::Limb(id, model.parent(id).ok().flatten())
                } else {
                    Owner::Part(id, bones == Some(true))
                };
            }
            bones = Some(bones != Some(false) && &*class == "Bone");
            match &*class {
                "MaterialVariant" => return Owner::All,
                class if class == material::SERVICE => return Owner::All,
                "Model" | "Tool" | "Actor" if worn => return Owner::Wearer(id),
                "Model" | "Tool" | "Actor" => return Owner::None,
                _ => {}
            }
            next = model.parent(id).ok().flatten();
        }
        Owner::None
    }

    /// Takes in an instance of the world that is no part.
    fn note(&mut self, model: &DataModel, id: InstanceId) {
        if model.is_a(id, "ForceField") == Ok(true) {
            self.fields.insert(id);
        }
        if constraints::shows(model, id) {
            self.drawn.insert(id);
        } else {
            self.drawn.remove(&id);
        }
    }

    fn forget(&mut self, id: InstanceId, all: &mut Blocks) {
        self.fields.remove(&id);
        self.drawn.remove(&id);
        self.remove(id, all);
    }

    fn remove(&mut self, id: InstanceId, all: &mut Blocks) {
        let Some(at) = self.at.remove(&id) else {
            return;
        };
        self.pins.remove(&id);
        self.skeletons.remove(&id);
        all.swap_remove(at);
        self.ids.swap_remove(at);
        self.lies.swap_remove(at);
        if let Some(moved) = self.ids.get(at) {
            self.at.insert(*moved, at);
        }
    }
}
