//! Which parts are drawn as meshes fitted to others: layered clothing on what wears it,
//! a `MeshPart` that a `WrapDeformer` reshapes, and the mesh an image drawn for a cage is
//! laid on by a `WrapTextureTransfer`.
//!
//! What a garment is fitted to and how is a [`Recipe`], read from the tree once and again
//! when something it is read from changes, which the tree's journal tells. A picture
//! names the mesh by its recipe, so garments alike on bodies alike are one mesh, and the
//! [feed](super::fitting) makes it. While a new one is made the last is shown.
//!
//! Garments are fitted to a body at rest, with its joints as they are with no animation,
//! and the picture says where its limbs are now, as it does of any mesh with bones.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::{DataModel, Follower, InstanceId, TreeChange};
use placewright_mesh::{bone_in_limb, limb_bone};
use placewright_render::Transform;

use super::models::{bones, within};
use super::recipe::{LimbOf, Recipe};
use super::wearer::Body;
use crate::placed;

pub(super) const LAYER: &str = "WrapLayer";
pub(super) const TARGET: &str = "WrapTarget";
pub(super) const DEFORMER: &str = "WrapDeformer";
pub(super) const TRANSFER: &str = "WrapTextureTransfer";

/// The property of `StarterPlayer` that turns layered clothing off.
pub(super) const LAYERED: &str = "LoadCharacterLayeredClothing";

/// The properties a recipe is read from.
const READ: [&str; 30] = [
    "Attachment0",
    "Attachment1",
    "AutoSkin",
    "BindOffset",
    "C0",
    "C1",
    "CFrame0",
    "CageMeshContent",
    "CageOrigin",
    "Enabled",
    "InitialSize",
    "MeshContent",
    "Name",
    "NonUniformScaleContent",
    "Order",
    "Part0",
    "Part1",
    "Puffiness",
    "ReferenceCageMeshContent",
    "ReferenceMeshContent",
    "ReferenceOrigin",
    "RotateUniformScaleContent",
    "ShrinkFactor",
    "Size",
    "TargetShaping",
    "UVMaxBound",
    "UVMinBound",
    "UniformScaleContent",
    "ZIndex",
    LAYERED,
];

/// A part of the body that a fitted garment follows.
#[derive(Debug)]
pub(super) struct Followed {
    pub part: InstanceId,
    pub bone: Rc<str>,
    pub has_bones: bool,
}

#[derive(Debug)]
pub(super) struct Fit {
    pub name: Rc<str>,
    pub recipe: Rc<Recipe>,
    pub limbs: Vec<Followed>,
}

/// The fit a part is to show, and the one it shows until then.
#[derive(Debug)]
pub(super) struct Fits {
    pub wanted: Rc<Fit>,
    pub shown: Option<Rc<Fit>>,
}

/// What draws a fitted part: the mesh, and where the limbs it follows are.
pub(crate) struct Look {
    pub mesh: Rc<str>,
    pub limbs: Vec<(Rc<str>, Transform)>,
}

#[derive(Default)]
struct State {
    follower: Option<Follower>,
    moves: Option<u64>,
    /// What each `WrapLayer`, `WrapDeformer` and `WrapTextureTransfer` is on: a model, or a part in none.
    wearers: HashMap<InstanceId, InstanceId>,
    /// The wearer each instance that was read is of.
    watched: HashMap<InstanceId, InstanceId>,
    /// The parts of each wearer that are fitted, and the `Decal`s laid on their cages.
    parts: HashMap<InstanceId, Vec<InstanceId>>,
    fits: HashMap<InstanceId, Fits>,
    /// The meshes that were made, and whether they could be.
    made: HashMap<Rc<str>, bool>,
}

/// The fitted parts of one tree.
#[derive(Default)]
pub(crate) struct Worn {
    state: RefCell<State>,
    /// Another number each time the recipes are others.
    revision: Cell<u64>,
}

impl Worn {
    pub fn of(model: &DataModel) -> Rc<Worn> {
        model.attached(model.root()).unwrap_or_default()
    }

    pub fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// Every fit that is wanted or shown.
    pub fn recipes(&self) -> HashMap<Rc<str>, Rc<Recipe>> {
        let state = self.state.borrow();
        let fits = state.fits.values();
        let all = fits.flat_map(|fits| fits.shown.iter().chain([&fits.wanted]));
        all.map(|fit| (fit.name.clone(), fit.recipe.clone()))
            .collect()
    }

    /// Hears that a mesh has been given to the renderer, or that it cannot be made.
    pub fn made(&self, name: &str, is_there: bool) {
        let mut state = self.state.borrow_mut();
        state.made.insert(name.into(), is_there);
        for fits in state.fits.values_mut() {
            if is_there && *fits.wanted.name == *name {
                fits.shown = Some(fits.wanted.clone());
            }
        }
        self.revision.set(self.revision.get() + 1);
    }

    /// Reads what has changed since it was last called.
    pub fn refresh(&self, model: &DataModel) {
        let state = &mut *self.state.borrow_mut();
        let none = |class: &str| model.instances_of(class).next().is_none();
        if none(LAYER) && none(DEFORMER) && none(TRANSFER) {
            if let Some(follower) = state.follower.take() {
                model.unfollow(follower);
                *state = State::default();
                self.revision.set(self.revision.get() + 1);
            }
            return;
        }
        let mut dirty: HashSet<InstanceId> = HashSet::new();
        let changes = state
            .follower
            .and_then(|follower| model.changes_for(follower));
        match changes {
            Some(changes) => state.sort(model, &changes, &mut dirty),
            None => {
                state.follower = Some(model.follow());
                state.moves = None;
                dirty.extend(state.parts.keys());
            }
        }
        if state.moves != Some(model.moves()) {
            state.moves = Some(model.moves());
            state.find_wearers(model, &mut dirty);
        }
        if dirty.is_empty() {
            return;
        }
        for wearer in dirty {
            state.read(model, wearer);
        }
        let named = |name: &Rc<str>, fits: &HashMap<InstanceId, Fits>| {
            fits.values().any(|fits| {
                let shown = fits.shown.as_ref().is_some_and(|fit| fit.name == *name);
                shown || fits.wanted.name == *name
            })
        };
        let fits = &state.fits;
        state.made.retain(|name, _| named(name, fits));
        self.revision.set(self.revision.get() + 1);
    }

    /// The mesh that the image of a `Decal` with a `WrapTextureTransfer` is laid on.
    /// `None` for a `Decal` that is drawn as any other, and `None` inside while there is
    /// nothing of it to see.
    pub fn laid(&self, decal: InstanceId) -> Option<Option<Rc<str>>> {
        let state = self.state.borrow();
        let fits = state.fits.get(&decal)?;
        if state.made.get(&fits.wanted.name) == Some(&false) {
            return Some(None);
        }
        Some(fits.shown.as_ref().map(|fit| fit.name.clone()))
    }

    /// What a part is drawn as, if it is fitted. A part whose fit cannot be made is
    /// drawn as if it had none.
    pub fn look(&self, model: &DataModel, part: InstanceId) -> Option<Look> {
        let state = self.state.borrow();
        let fits = state.fits.get(&part)?;
        if state.made.get(&fits.wanted.name) == Some(&false) {
            return None;
        }
        let fit = fits.shown.as_ref().unwrap_or(&fits.wanted);
        let back = model.read(part).cframe("CFrame")?.inverse();
        let mut limbs = Vec::with_capacity(fit.limbs.len());
        for limb in &fit.limbs {
            let Some(at) = model.read(limb.part).cframe("CFrame") else {
                continue;
            };
            let at = placed(back * at);
            limbs.push((limb.bone.clone(), at));
            if limb.has_bones {
                let mut own = Vec::new();
                bones(model, limb.part, &Transform::IDENTITY, &mut own, 0);
                let named = own.into_iter().map(|(name, bone)| {
                    let name = format!("{}/{name}", limb.bone);
                    (name.into(), within(&at, &bone))
                });
                limbs.extend(named);
            }
        }
        Some(Look {
            mesh: fit.name.clone(),
            limbs,
        })
    }
}

impl State {
    /// Finds the wearers that changes are of.
    fn sort(&self, model: &DataModel, changes: &[TreeChange], dirty: &mut HashSet<InstanceId>) {
        let of = |id: &InstanceId| self.watched.get(id).copied();
        for change in changes {
            match change {
                TreeChange::Property { property, .. } if **property == *LAYERED => {
                    dirty.extend(self.parts.keys());
                }
                TreeChange::Property { id, property } => {
                    // The place of a part is written at every step, and is none of these.
                    if let Some(wearer) = of(id).filter(|_| READ.contains(&&**property)) {
                        dirty.insert(wearer);
                    }
                }
                TreeChange::Parent { id, from } => {
                    let now = model.parent(*id).ok().flatten();
                    let ends = [Some(*id), now, *from].into_iter().flatten();
                    dirty.extend(ends.filter_map(|id| of(&id)));
                }
            }
        }
    }

    /// Finds what each wrap is on, as things have moved in the tree.
    fn find_wearers(&mut self, model: &DataModel, dirty: &mut HashSet<InstanceId>) {
        let mut now = HashMap::new();
        for class in [LAYER, DEFORMER, TRANSFER] {
            for wrap in model.instances_of(class) {
                if let Some(wearer) = wearer_of(model, wrap) {
                    now.insert(wrap, wearer);
                }
            }
        }
        for (wrap, wearer) in &now {
            if self.wearers.get(wrap) != Some(wearer) {
                dirty.insert(*wearer);
            }
        }
        for (wrap, wearer) in &self.wearers {
            if now.get(wrap) != Some(wearer) {
                dirty.insert(*wearer);
            }
        }
        self.wearers = now;
    }

    fn read(&mut self, model: &DataModel, wearer: InstanceId) {
        let had = self.parts.remove(&wearer).unwrap_or_default();
        self.watched.retain(|_, of| *of != wearer);
        let mut old: HashMap<InstanceId, Fits> = HashMap::new();
        for part in had {
            old.extend(self.fits.remove(&part).map(|fits| (part, fits)));
        }
        if !self.wearers.values().any(|of| *of == wearer) {
            return;
        }
        let body = Body::read(model, wearer);
        for id in &body.all {
            self.watched.insert(*id, wearer);
        }
        let mut parts = Vec::new();
        for (part, mut recipe, limbs) in body.recipes(model, &old) {
            let last = old.remove(&part);
            if let Some(last) = &last {
                recipe.settle(&last.wanted.recipe);
            }
            let kept = last.as_ref().filter(|last| {
                let ids = |fit: &Fit| fit.limbs.iter().map(|limb| limb.part).collect::<Vec<_>>();
                *last.wanted.recipe == recipe && ids(&last.wanted) == limbs
            });
            let wanted = match kept {
                Some(last) => last.wanted.clone(),
                None => Rc::new(Fit::new(recipe, &limbs)),
            };
            let is_made = self.made.get(&wanted.name) == Some(&true);
            let shown = if is_made {
                Some(wanted.clone())
            } else {
                last.and_then(|last| last.shown)
            };
            parts.push(part);
            self.fits.insert(part, Fits { wanted, shown });
        }
        self.parts.insert(wearer, parts);
    }
}

impl Fit {
    fn new(recipe: Recipe, limbs: &[InstanceId]) -> Fit {
        let of = match &recipe {
            Recipe::Worn(outfit) => &outfit.limbs[..],
            Recipe::Reshaped { .. } | Recipe::Transferred { .. } => &[],
        };
        let follow = |(number, (part, limb)): (usize, (&InstanceId, &LimbOf))| Followed {
            part: *part,
            bone: limb_bone(number).into(),
            has_bones: !limb.bones.is_empty(),
        };
        debug_assert_eq!(bone_in_limb(0, "a"), format!("{}/a", limb_bone(0)));
        Fit {
            name: recipe.name(),
            limbs: limbs.iter().zip(of).enumerate().map(follow).collect(),
            recipe: Rc::new(recipe),
        }
    }
}

/// The model a wrap is worn in: the first it is under, but for what is itself worn. One
/// in no model is of its own part. `None` for one that is not under `top`.
fn wearer_of(model: &DataModel, wrap: InstanceId) -> Option<InstanceId> {
    // What is drawn is in the world or in a viewport.
    let is_top = |id: InstanceId| {
        ["Workspace", "ViewportFrame"]
            .iter()
            .any(|class| model.is_a(id, class) == Ok(true))
    };
    let up = |id: InstanceId| model.parent(id).ok().flatten();
    let mut part = up(wrap)?;
    if model.is_a(part, "Decal") == Ok(true) {
        part = up(part)?;
    }
    let mut wearer = None;
    let mut at = part;
    while !is_top(at) {
        let holds = |class| model.is_a(at, class) == Ok(true);
        if wearer.is_none() && holds("Model") && !holds("WorldRoot") {
            wearer = Some(at);
        }
        at = up(at)?;
    }
    Some(wearer.unwrap_or(part))
}
