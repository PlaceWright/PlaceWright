//! Which bones move each point of a fitted garment.

use std::collections::HashMap;

use super::cage::{Known, Outside};
use super::plain::{is_plain, Plain};
use super::{bone_in_limb, limb_bone, Garment, Limb, Vector};
use crate::edit::near::apart;
use crate::math::sub;
use crate::{Bone, Frame, Mesh};

/// Up to four bones and each one's share.
pub(super) type Shares = [(u16, f32); 4];

/// The joints that say how a garment's own points take the bones of the body: one that
/// follows takes those of the nearest that leads.
const LEADER: &str = "RBX_Leader";
const FOLLOWER: &str = "RBX_Follower";

/// The shares of three corners, by how much of a point each is.
pub(super) fn mixed_shares(of: [Shares; 3], by: [f32; 3]) -> Shares {
    let all = of.iter().zip(by).flat_map(|(shares, by)| {
        let each = shares.iter();
        each.map(move |(bone, share)| (*bone, share * by.max(0.0)))
    });
    most(all)
}

/// The four largest of some shares, those of one bone together, made to add up to 1.
fn most(all: impl Iterator<Item = (u16, f32)>) -> Shares {
    let mut sums: Vec<(u16, f32)> = Vec::new();
    for (bone, share) in all.filter(|(_, share)| *share > 0.0) {
        match sums.iter_mut().find(|(known, _)| *known == bone) {
            Some((_, sum)) => *sum += share,
            None => sums.push((bone, share)),
        }
    }
    sums.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    sums.truncate(4);
    let whole: f32 = sums.iter().map(|(_, share)| share).sum();
    let mut out = Shares::default();
    for (slot, (bone, share)) in out.iter_mut().zip(sums) {
        *slot = (bone, share / whole);
    }
    out
}

/// The bones of a fitted garment: the part it is in, each limb, the bones in each limb
/// and its own.
pub(super) struct Skins {
    bones: Vec<Bone>,
    /// Which each limb is, and each bone of each limb's mesh.
    limbs: Vec<u16>,
    in_limbs: Vec<Vec<u16>>,
    /// Which each bone of the garment's own mesh is.
    own: Vec<u16>,
}

impl Skins {
    pub fn of(limbs: &[Limb], garment: &Garment) -> Skins {
        let bone = |name: String, parent, rest| Bone { name, parent, rest };
        // The garment's own part moves what no bone does.
        let mut bones = vec![bone(String::new(), None, Frame::IDENTITY)];
        let mut named: HashMap<&str, u16> = HashMap::new();
        let mut of_limbs = Vec::new();
        for (number, limb) in limbs.iter().enumerate() {
            let at = bones.len() as u16;
            of_limbs.push(at);
            named.entry(&limb.name).or_insert(at);
            bones.push(bone(limb_bone(number), None, limb.rest));
        }
        let mut in_limbs = Vec::new();
        for (number, limb) in limbs.iter().enumerate() {
            let own = usize::from(of_limbs[number]);
            let mut these: Vec<u16> = Vec::new();
            for joint in limb.mesh.iter().flat_map(|(mesh, _)| &mesh.bones) {
                let moves = limb.bones.contains(&joint.name);
                these.push(if let (true, Some((_, stretch))) = (moves, &limb.mesh) {
                    let rest = limb.rest.then(&stretch.frame(&joint.rest));
                    let name = bone_in_limb(number, &joint.name);
                    bones.push(bone(name, Some(own), rest));
                    bones.len() as u16 - 1
                } else if let Some(limb) = named.get(&*joint.name) {
                    // The skeleton of a whole body in the mesh of one limb.
                    *limb
                } else {
                    let holder = joint.parent.and_then(|parent| these.get(parent));
                    holder.copied().unwrap_or(own as u16)
                });
            }
            in_limbs.push(these);
        }
        let mut in_body: HashMap<&str, u16> = HashMap::new();
        for (limb, these) in limbs.iter().zip(&in_limbs) {
            for (joint, at) in limb
                .mesh
                .iter()
                .flat_map(|(mesh, _)| &mesh.bones)
                .zip(these)
            {
                in_body.entry(&joint.name).or_insert(*at);
            }
        }
        let mut own: Vec<u16> = Vec::new();
        for joint in &garment.mesh.bones {
            let holder = joint.parent.and_then(|parent| own.get(parent)).copied();
            let name = &*joint.name;
            own.push(if let Some(limb) = named.get(name) {
                *limb
            } else if garment.bones.contains(&joint.name) {
                let rest = garment.bind.then(&garment.stretch.frame(&joint.rest));
                let parent = holder.map(usize::from);
                bones.push(bone(name.to_owned(), parent, rest));
                bones.len() as u16 - 1
            } else if let Some(at) = in_body.get(name) {
                *at
            } else {
                holder.unwrap_or(0)
            });
        }
        Skins {
            bones,
            limbs: of_limbs,
            in_limbs,
            own,
        }
    }

    pub fn bones(&self) -> Vec<Bone> {
        self.bones.clone()
    }

    /// The surfaces of the body, each point with the bones that move the body there:
    /// those that garments pair with by their image, and the plain ones.
    pub fn surfaces(&self, limbs: &[Limb]) -> (Vec<Outside>, Vec<Plain>) {
        let (mut paired, mut plain) = (Vec::new(), Vec::new());
        for (number, limb) in limbs.iter().enumerate() {
            let Some(cage) = limb.cage.as_ref() else {
                continue;
            };
            let bent = limb.mesh.as_ref().filter(|(mesh, _)| {
                let these = &self.in_limbs[number];
                !mesh.weights.is_empty() && these.iter().any(|bone| *bone != self.limbs[number])
            });
            let skin: Vec<(Vector, Shares)> = bent.map_or_else(Vec::new, |(mesh, stretch)| {
                let points = mesh.vertices.iter().zip(&mesh.weights);
                let own = points.map(|(vertex, weights)| {
                    let at = limb.rest.place(stretch.point(vertex.position));
                    (at, renamed(weights, &self.in_limbs[number]))
                });
                own.collect()
            });
            let corners = cage.corners(&limb.rest).into_iter();
            let known = corners.map(|at| {
                let near = skin
                    .iter()
                    .min_by(|a, b| apart(a.0, at).total_cmp(&apart(b.0, at)));
                let alone = [(self.limbs[number], 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
                Known::still(at, near.map_or(alone, |(_, shares)| *shares))
            });
            if is_plain(&cage.mesh) {
                plain.push(Plain::new(known.collect(), &cage.mesh.triangles));
            } else {
                paired.push(Outside::new(cage, known.collect()));
            }
        }
        (paired, plain)
    }

    /// The limbs a point is near, by their boxes, for one that is on no cage.
    pub fn near(&self, limbs: &[Limb], at: Vector) -> Shares {
        let each = limbs.iter().zip(&self.limbs).map(|(limb, bone)| {
            let inside = limb.rest.inverse().place(at);
            let nearest = [0, 1, 2].map(|axis| {
                let half = limb.size[axis].abs() / 2.0;
                inside[axis].clamp(-half, half)
            });
            let off = sub(inside, nearest);
            let away = off.iter().map(|n| n * n).sum::<f32>().sqrt() + 0.05;
            (*bone, away.powi(-4))
        });
        most(each)
    }

    /// The weights a garment came with, by the bones of the body it is on.
    pub fn own_weights(&self, mesh: &Mesh) -> Vec<Shares> {
        let each = mesh.weights.iter();
        each.map(|weights| renamed(weights, &self.own)).collect()
    }
}

fn renamed(weights: &Shares, bones: &[u16]) -> Shares {
    most(weights.iter().map(|(bone, share)| {
        let bone = bones.get(usize::from(*bone)).copied();
        (bone.unwrap_or(0), *share)
    }))
}

/// Gives each point of a garment that is to follow the bones of the nearest that leads.
pub(super) fn follow_leaders(mesh: &Mesh, weights: &mut [Shares]) {
    let named = |name: &str| mesh.bones.iter().position(|bone| bone.name == name);
    let (Some(leader), Some(follower)) = (named(LEADER), named(FOLLOWER)) else {
        return;
    };
    let of = |bone: usize| {
        let points = mesh.weights.iter().enumerate();
        let whole = points.filter(move |(_, weights)| {
            let most = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1));
            most.is_some_and(|(most, share)| usize::from(*most) == bone && *share > 0.5)
        });
        whole.map(|(point, _)| point).collect::<Vec<_>>()
    };
    let leaders = of(leader);
    for point in of(follower) {
        let at = mesh.vertices[point].position;
        let off = |other: &usize| apart(mesh.vertices[*other].position, at);
        let nearest = leaders.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        if let Some(nearest) = nearest {
            weights[point] = weights[*nearest];
        }
    }
}
