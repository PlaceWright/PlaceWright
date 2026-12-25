//! What a model that wears something is made of: its limbs and what is on them, at rest.
//! See [fitted parts](super::worn).

use std::collections::{HashMap, HashSet, VecDeque};

use placewright_core::value::CFrame;
use placewright_core::{constraint, made, DataModel, InstanceId};
use placewright_render::Transform;

use super::models::{bones, file};
use super::recipe::{CageOf, LayerOf, LimbOf, Outfit, Recipe, Shape, MAPS};
use super::worn::{Fits, DEFORMER, LAYER, LAYERED, TARGET, TRANSFER};

/// `LoadCharacterLayeredClothing` where it is off.
const DISABLED: u32 = 1;

/// What a wearer is made of.
pub(super) struct Body {
    pub all: Vec<InstanceId>,
    /// Where each part is at rest among those it is joined to, and which those are.
    placed: HashMap<InstanceId, (usize, CFrame)>,
    limbs: Vec<(InstanceId, LimbOf)>,
    layers: Vec<(InstanceId, InstanceId, LayerOf)>,
    root: Option<InstanceId>,
    skins: bool,
}

fn frame(model: &DataModel, id: InstanceId, name: &str) -> CFrame {
    model.read(id).cframe(name).unwrap_or(CFrame::IDENTITY)
}

/// What an instance holds together, and where the second is seen from the first with no
/// animation. A joint that is off, as those of a body that has gone limp are, still says
/// how the body is made.
fn joined(model: &DataModel, id: InstanceId) -> Option<(InstanceId, InstanceId, CFrame)> {
    let read = model.read(id);
    if read.is("JointInstance") || read.is("WeldConstraint") {
        let part = |name: &str| read.instance_of(name, "BasePart");
        let (one, two) = (part("Part0")?, part("Part1")?);
        let between = if read.is("JointInstance") {
            frame(model, id, "C0") * frame(model, id, "C1").inverse()
        } else {
            read.cframe("CFrame0").unwrap_or_else(|| {
                frame(model, one, "CFrame").inverse() * frame(model, two, "CFrame")
            })
        };
        return Some((one, two, between));
    }
    if !read.is("RigidConstraint") && !read.is("AnimationConstraint") {
        return None;
    }
    let seats = constraint::attachments(model, id)?.map(|one| constraint::seat(model, one));
    let [Some((Some(one), first)), Some((Some(two), second))] = seats else {
        return None;
    };
    Some((one, two, first * second.inverse()))
}

/// Whether an animation moves a part by this joint.
fn is_animated(model: &DataModel, joint: InstanceId) -> bool {
    let read = model.read(joint);
    read.is("Motor6D") || read.is("AnimationConstraint")
}

fn shape_of(model: &DataModel, part: InstanceId) -> Option<Shape> {
    let read = model.read(part);
    if !read.is("MeshPart") {
        return None;
    }
    let content = read
        .content("MeshContent")
        .filter(|name| !name.is_empty())?;
    let edited = made::edited(&content).map(|edited| (edited.size, edited.middle));
    Some(Shape {
        mesh: file(&content),
        size: read.finite_vector("Size")?,
        edited,
    })
}

fn cage_of(model: &DataModel, wrap: InstanceId, mesh: &str, origin: &str) -> Option<CageOf> {
    let content = model.read(wrap).content(mesh);
    Some(CageOf {
        mesh: file(&content.filter(|name| !name.is_empty())?),
        origin: frame(model, wrap, origin),
    })
}

fn child_of(model: &DataModel, part: InstanceId, class: &str) -> Option<InstanceId> {
    model.find_first_child_of_class(part, class).ok().flatten()
}

/// The cage a part has in a child of this class.
fn cage_in(model: &DataModel, part: InstanceId, class: &str) -> Option<CageOf> {
    let wrap = child_of(model, part, class)?;
    cage_of(model, wrap, "CageMeshContent", "CageOrigin")
}

impl Body {
    pub fn read(model: &DataModel, wearer: InstanceId) -> Body {
        let mut all = vec![wearer];
        all.extend(model.descendants(wearer).unwrap_or_default());
        let is = |id: InstanceId, class: &str| model.is_a(id, class) == Ok(true);
        let mut joints = Vec::new();
        let mut animated = HashSet::new();
        for id in &all {
            if let Some(joint) = joined(model, *id) {
                if is_animated(model, *id) {
                    animated.extend([joint.0, joint.1]);
                }
                joints.push(joint);
            }
        }
        let parts: Vec<InstanceId> = all
            .iter()
            .copied()
            .filter(|id| is(*id, "BasePart"))
            .collect();
        // What is worn or held is no part of the body.
        let carried: HashSet<InstanceId> = all
            .iter()
            .filter(|id| is(**id, "Accoutrement") || is(**id, "Tool"))
            .flat_map(|id| model.descendants(*id).unwrap_or_default())
            .collect();
        let mut layers = Vec::new();
        for part in &parts {
            let Some(wrap) = child_of(model, *part, LAYER) else {
                continue;
            };
            layers.extend(layer_of(model, *part, wrap).map(|layer| (*part, wrap, layer)));
        }
        // Those of one order lie as the tree has them.
        layers.sort_by_key(|(_, wrap, _)| model.read(*wrap).whole("Order", 1));
        let root = parts.iter().copied().find(|part| {
            let name = model.name(*part);
            name.is_ok_and(|name| *name == *placewright_core::humanoid::ROOT_PART_NAME)
        });
        let mut limbs = Vec::new();
        for part in &parts {
            let is_layer = layers.iter().any(|(of, _, _)| of == part);
            if is_layer || carried.contains(part) {
                continue;
            }
            let cage = cage_in(model, *part, TARGET)
                .map(|own| cage_in(model, *part, DEFORMER).unwrap_or(own));
            if cage.is_none() && (!animated.contains(part) || Some(*part) == root) {
                continue;
            }
            let mut own = Vec::new();
            bones(model, *part, &Transform::IDENTITY, &mut own, 0);
            let limb = LimbOf {
                name: model.name(*part).unwrap_or_default(),
                rest: CFrame::IDENTITY,
                size: model.read(*part).finite_vector("Size").unwrap_or([1.0; 3]),
                shape: shape_of(model, *part),
                cage,
                bones: own.into_iter().map(|(name, _)| name).collect(),
            };
            limbs.push((*part, limb));
        }
        let starter = model.service("StarterPlayer");
        let layered = starter.map(|id| model.read(id).item(LAYERED, 0));
        Body {
            placed: at_rest(&parts, &joints),
            all,
            limbs,
            layers,
            root,
            skins: layered != Some(DISABLED),
        }
    }

    /// Where a part is seen from another, if joints lead there.
    fn seen(&self, from: InstanceId, part: InstanceId) -> Option<CFrame> {
        let (group, from) = self.placed.get(&from)?;
        let (other, at) = self.placed.get(&part)?;
        (group == other).then(|| from.inverse() * *at)
    }

    /// Each part that is fitted, with what it is made of and the limbs it follows. A part
    /// whose joints have gone is where `old` last had it.
    pub fn recipes(
        &self,
        model: &DataModel,
        old: &HashMap<InstanceId, Fits>,
    ) -> Vec<(InstanceId, Recipe, Vec<InstanceId>)> {
        let mut recipes = Vec::new();
        for (part, wrap, _) in &self.layers {
            let last = old.get(part).map(|fits| &fits.wanted);
            let was = |limb: InstanceId| {
                let last = last?;
                let Recipe::Worn(outfit) = &*last.recipe else {
                    return None;
                };
                let at = last.limbs.iter().position(|of| of.part == limb)?;
                Some(outfit.limbs.get(at)?.rest)
            };
            let mut ids = Vec::new();
            let mut limbs = Vec::new();
            for (id, limb) in &self.limbs {
                if let Some(rest) = self.seen(*part, *id).or_else(|| was(*id)) {
                    ids.push(*id);
                    limbs.push(LimbOf {
                        rest: evened(rest),
                        ..limb.clone()
                    });
                }
            }
            if limbs.is_empty() {
                continue;
            }
            // A layer that joints no longer lead to is where it was seen from a limb.
            let through = |other: InstanceId| {
                self.seen(*part, other).or_else(|| {
                    let theirs = old.get(&other)?;
                    let Recipe::Worn(outfit) = &*theirs.wanted.recipe else {
                        return None;
                    };
                    let first = theirs.wanted.limbs.first()?.part;
                    let at = ids.iter().position(|id| *id == first)?;
                    Some(limbs[at].rest * outfit.limbs.first()?.rest.inverse())
                })
            };
            let mut own = 0;
            let mut layers = Vec::new();
            for (other, _, layer) in &self.layers {
                if other == part {
                    own = layers.len();
                    layers.push(layer.clone());
                } else if let Some(at) = through(*other) {
                    layers.push(LayerOf {
                        at: evened(at),
                        ..layer.clone()
                    });
                }
            }
            let read = model.read(*wrap);
            let mut bones_in = Vec::new();
            bones(model, *part, &Transform::IDENTITY, &mut bones_in, 0);
            let root = self.root.and_then(|root| self.seen(*part, root));
            let maps = MAPS.map(|map| read.content(map).filter(|name| !name.is_empty()));
            let has_maps = maps.iter().any(Option::is_some);
            let outfit = Outfit {
                limbs,
                layers,
                own,
                bind: read.cframe("BindOffset").unwrap_or(CFrame::IDENTITY),
                shrink: read.number("ShrinkFactor", 0.0),
                auto_skin: if self.skins {
                    read.item("AutoSkin", 0)
                } else {
                    0
                },
                bones: bones_in.into_iter().map(|(name, _)| name).collect(),
                maps,
                shaping: if has_maps {
                    read.number("TargetShaping", 0.0)
                } else {
                    0.0
                },
                axes: evened(root.unwrap_or(CFrame::IDENTITY)).rotation,
            };
            recipes.push((*part, Recipe::Worn(Box::new(outfit)), ids));
        }
        for part in &self.all {
            let Some(to) = cage_in(model, *part, DEFORMER) else {
                continue;
            };
            let shape = shape_of(model, *part);
            if let Some((shape, from)) = shape.zip(cage_in(model, *part, TARGET)) {
                recipes.push((*part, Recipe::Reshaped { shape, from, to }, Vec::new()));
            }
        }
        for part in &self.all {
            let transferred = transferred(model, *part).into_iter();
            recipes.extend(transferred.map(|(decal, recipe)| (decal, recipe, Vec::new())));
        }
        recipes
    }
}

/// How far the first image a `WrapTextureTransfer` lays on a part is off its mesh, and
/// each more than the last, in studs.
const LIFT: f32 = 0.004;

/// What the images that `WrapTextureTransfer`s lay on a part are on, each by its `Decal`.
/// The lowest `ZIndex` is the nearest to the mesh.
fn transferred(model: &DataModel, part: InstanceId) -> Vec<(InstanceId, Recipe)> {
    let children = model.children(part).unwrap_or_default().into_iter();
    let decals = children.filter(|child| model.is_a(*child, "Decal") == Ok(true));
    let mut found: Vec<_> = decals
        .filter_map(|decal| Some((decal, child_of(model, decal, TRANSFER)?)))
        .collect();
    let Some((shape, cage)) = (!found.is_empty())
        .then(|| shape_of(model, part).zip(cage_in(model, part, TARGET)))
        .flatten()
    else {
        return Vec::new();
    };
    found.sort_by_key(|(decal, _)| model.read(*decal).whole("ZIndex", 1));
    let recipe = |(above, (decal, transfer)): (usize, (InstanceId, InstanceId))| {
        let read = model.read(transfer);
        let reference = read.content("ReferenceCageMeshContent");
        let made = Recipe::Transferred {
            shape: shape.clone(),
            cage: cage.clone(),
            reference: reference
                .filter(|name| !name.is_empty())
                .map(|name| file(&name)),
            bounds: [
                read.pair("UVMinBound").unwrap_or([f32::INFINITY; 2]),
                read.pair("UVMaxBound").unwrap_or([f32::NEG_INFINITY; 2]),
            ],
            lift: LIFT * (above + 1) as f32,
        };
        (decal, made)
    };
    found.into_iter().enumerate().map(recipe).collect()
}

/// A frame with what is too small to tell left off, so that alike bodies have alike
/// recipes wherever they stand.
fn evened(at: CFrame) -> CFrame {
    // Adding nothing makes a zero of a negative one.
    let even = |n: f32| (n * 10_000.0).round() / 10_000.0 + 0.0;
    CFrame {
        position: at.position.map(even),
        rotation: at.rotation.map(|row| row.map(even)),
    }
}

/// What a `WrapLayer` says of its part, if it is on and has both its cages.
fn layer_of(model: &DataModel, part: InstanceId, wrap: InstanceId) -> Option<LayerOf> {
    let read = model.read(wrap);
    if !read.flag("Enabled", true) {
        return None;
    }
    Some(LayerOf {
        at: CFrame::IDENTITY,
        shape: shape_of(model, part)?,
        inner: cage_of(model, wrap, "ReferenceMeshContent", "ReferenceOrigin")?,
        outer: cage_of(model, wrap, "CageMeshContent", "CageOrigin")?,
        puffiness: read.number("Puffiness", 1.0),
    })
}

/// Where each part is among those that joints lead to from it.
fn at_rest(
    parts: &[InstanceId],
    joints: &[(InstanceId, InstanceId, CFrame)],
) -> HashMap<InstanceId, (usize, CFrame)> {
    let mut beside: HashMap<InstanceId, Vec<(InstanceId, CFrame)>> = HashMap::new();
    for (one, two, between) in joints {
        beside.entry(*one).or_default().push((*two, *between));
        let back = between.inverse();
        beside.entry(*two).or_default().push((*one, back));
    }
    let mut placed = HashMap::new();
    for (group, first) in parts.iter().enumerate() {
        if placed.contains_key(first) {
            continue;
        }
        placed.insert(*first, (group, CFrame::IDENTITY));
        // The nearest first, so a part held twice is where the shorter way puts it.
        let mut todo = VecDeque::from([(*first, CFrame::IDENTITY)]);
        while let Some((part, at)) = todo.pop_front() {
            for (next, between) in beside.get(&part).into_iter().flatten() {
                if !placed.contains_key(next) {
                    let at = at * *between;
                    placed.insert(*next, (group, at));
                    todo.push_back((*next, at));
                }
            }
        }
    }
    placed
}
