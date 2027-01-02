//! Inverse kinematics: `IKControl`s, each of which turns the joints of a chain so that its
//! end reaches, or looks at, a target.
//!
//! - [`links`]: which joint moves each part and bone of a rig, and where each now is.
//! - [`limit`]: how far the constraints on a joint let it turn.
//! - [`solver`]: the arithmetic of one chain.
//!
//! [`Controls`] runs all of them once the animations have posed the joints, and writes what
//! it finds over those poses, as the joints' `Transform`s. It keeps what a smoothed target
//! needs from step to step and nothing else: the pose itself is in the tree.

mod limit;
mod links;
mod solver;

use std::collections::BTreeMap;

use placewright_core::value::vector::{add, direction, length, scale, sub};
use placewright_core::value::{slerp, CFrame};
use placewright_core::{DataModel, InstanceId};

use crate::pose::JointPose;
use links::{is_finite, Links, CLASS, DEEPEST};
use solver::{solve, Goal, Limb, Node, Task};

/// The item of `IKControlConstraintSupport` that has controls take no notice of
/// constraints.
const NO_LIMITS: u32 = 1;

/// The items of `IKControlType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Transform,
    Position,
    Rotation,
    LookAt,
}

impl Kind {
    fn from_number(number: u32) -> Kind {
        match number {
            1 => Kind::Position,
            2 => Kind::Rotation,
            3 => Kind::LookAt,
            _ => Kind::Transform,
        }
    }
}

/// The chain of a control: the joints from the one that moves its root to the one that
/// moves its end.
struct Chain {
    /// What it hangs from.
    above: InstanceId,
    /// What each joint moves.
    moved: Vec<InstanceId>,
    joints: Vec<InstanceId>,
    /// Where each joint is seen from what it moves.
    ends: Vec<CFrame>,
    nodes: Vec<Node>,
    /// The end effector, seen from the last joint.
    tip: CFrame,
}

/// A target that what follows it comes to rest at: a spring damped so that it never goes
/// past.
#[derive(Clone, Copy, Debug)]
struct Smoothed {
    /// What the chain hung from and whether it looked at something: of another chain or
    /// another kind of target, this says nothing.
    of: (InstanceId, bool),
    position: [f64; 3],
    speed: [f64; 3],
    turn: [f64; 4],
    turning: [f64; 4],
}

fn spring<const N: usize>(
    now: &mut [f64; N],
    speed: &mut [f64; N],
    goal: [f64; N],
    time: f64,
    dt: f64,
) {
    let rate = 2.0 / time;
    let fade = (-rate * dt).exp();
    for axis in 0..N {
        let off = now[axis] - goal[axis];
        let step = (speed[axis] + rate * off) * dt;
        speed[axis] = (speed[axis] - rate * step) * fade;
        now[axis] = goal[axis] + (off + step) * fade;
    }
}

impl Smoothed {
    fn at(of: (InstanceId, bool), frame: &CFrame) -> Smoothed {
        Smoothed {
            of,
            position: frame.position.map(f64::from),
            speed: [0.0; 3],
            turn: frame.to_quaternion(),
            turning: [0.0; 4],
        }
    }

    fn follow(&mut self, goal: &CFrame, time: f64, dt: f64) {
        let mut turn = goal.to_quaternion();
        // A quaternion and its negative are the same turn: go the short way.
        let along: f64 = turn.iter().zip(self.turn).map(|(a, b)| a * b).sum();
        if along < 0.0 {
            turn = turn.map(|n| -n);
        }
        let position = goal.position.map(f64::from);
        spring(&mut self.position, &mut self.speed, position, time, dt);
        spring(&mut self.turn, &mut self.turning, turn, time, dt);
    }

    fn frame(&self) -> CFrame {
        let length: f64 = self.turn.iter().map(|n| n * n).sum::<f64>().sqrt();
        let turn = if length > 1e-9 {
            self.turn
        } else {
            JointPose::REST.rotation
        };
        CFrame::from_quaternion(self.position.map(|n| n as f32), turn)
    }
}

/// What is kept of one control from step to step.
#[derive(Debug, Default)]
struct Control {
    smoothed: Option<Smoothed>,
    /// Where it last aimed, in the world: before smoothing and after.
    aimed: Option<[CFrame; 2]>,
    /// Whether the last step solved it.
    is_solved: bool,
}

/// Every `IKControl` of a tree that has been solved.
#[derive(Debug, Default)]
pub struct Controls {
    of: BTreeMap<InstanceId, Control>,
    rigs: BTreeMap<InstanceId, Links>,
    /// The joints the last step turned.
    joints: Vec<InstanceId>,
    /// The `Animator`s whose rigs it turned joints of.
    animators: Vec<InstanceId>,
}

/// The `Animator` of a control: that of the `Humanoid`, the `AnimationController` or the
/// model it is in; and the rig it poses. Only one in a world is there to be posed.
fn animator_of(model: &DataModel, control: InstanceId) -> Option<(InstanceId, InstanceId)> {
    let is = |id, class: &str| model.is_a(id, class) == Ok(true);
    let child = |id, class: &str| model.find_first_child_of_class(id, class).ok().flatten();
    let in_holder = |holder| {
        let animator = child(holder, "Animator")?;
        Some((animator, model.parent(holder).ok()??))
    };
    let mut above = model.parent(control).ok()??;
    let found = loop {
        if is(above, "Animator") {
            let holder = model.parent(above).ok()??;
            break in_holder(holder)?;
        }
        if is(above, "Humanoid") || is(above, "AnimationController") {
            break in_holder(above)?;
        }
        if is(above, "Model") {
            let holder = child(above, "Humanoid").or_else(|| child(above, "AnimationController"));
            if let Some(found) = holder.and_then(in_holder) {
                break found;
            }
        }
        above = model.parent(above).ok()??;
    };
    let mut above = Some(found.1);
    while let Some(id) = above {
        if is(id, "WorldRoot") {
            return Some(found);
        }
        above = model.parent(id).ok()?;
    }
    None
}

/// What a limb is by the names of its ends, as the reference of `IKControl.Pole` says.
fn limb(model: &DataModel, root: InstanceId, end: InstanceId) -> Limb {
    let (Ok(root), Ok(end)) = (model.name(root), model.name(end)) else {
        return Limb::Other;
    };
    for side in ["Left", "Right"] {
        let is = |name: &str, of: &str| name.strip_prefix(side) == Some(of);
        if is(&root, "UpperLeg") && is(&end, "Foot") {
            return Limb::Leg;
        }
        if is(&root, "UpperArm") && is(&end, "Hand") {
            return Limb::Arm;
        }
    }
    Limb::Other
}

impl Chain {
    /// Reads the chain of a control, with its joints as they are posed now.
    ///
    /// A root that the end does not hang from, and that hangs from the same rig, makes a
    /// chain of every joint above the end.
    fn read(model: &DataModel, links: &Links, control: InstanceId) -> Option<Chain> {
        let read = model.read(control);
        let end = links.spot(model, read.instance("EndEffector")?)?;
        let root = named_root(model, links, read.instance("ChainRoot")?)?;
        let mut moved = Vec::new();
        let mut above = end.on;
        while let Some(link) = links.link_of(above) {
            if moved.len() == DEEPEST {
                return None;
            }
            moved.push(above);
            let was = above;
            above = link.above;
            if was == root {
                break;
            }
        }
        if !moved.contains(&root) && top(links, root) != above {
            return None;
        }
        moved.reverse();

        let has_limits = model.service("Workspace").is_none_or(|workspace| {
            model.read(workspace).item("IKControlConstraintSupport", 0) != NO_LIMITS
        });
        let mut chain = Chain {
            above,
            joints: Vec::with_capacity(moved.len()),
            ends: Vec::with_capacity(moved.len()),
            nodes: Vec::with_capacity(moved.len()),
            tip: CFrame::IDENTITY,
            moved: Vec::new(),
        };
        let (mut holder, mut from) = (above, CFrame::IDENTITY);
        let mut before = CFrame::IDENTITY;
        for id in &moved {
            let joint = links.link_of(*id)?.joint;
            let [c0, c1] = links.ends(model, joint);
            let seat = from * c0;
            let posed = model.place(joint, "Transform").unwrap_or(CFrame::IDENTITY);
            let frame = before * seat * posed;
            let limit = if has_limits {
                links.limit(model, [holder, *id], [c0, c1])
            } else {
                None
            };
            chain.nodes.push(Node { frame, seat, limit });
            chain.joints.push(joint);
            chain.ends.push(c1);
            (holder, from, before) = (*id, c1.inverse(), frame);
        }
        chain.tip = chain.ends.last()?.inverse() * end.at;
        chain.moved = moved;
        Some(chain)
    }

    /// Where the chain's nodes are in the world.
    fn places(&self, model: &DataModel, links: &Links) -> Vec<CFrame> {
        let base = links.place(model, self.above);
        self.nodes.iter().map(|node| base * node.frame).collect()
    }

    fn is_finite(&self) -> bool {
        is_finite(&self.tip) && self.nodes.iter().all(|node| is_finite(&node.frame))
    }

    /// What each joint's `Transform` is to be: the turn that has it where it is now, and the
    /// move it had.
    fn poses(&self, model: &DataModel) -> Vec<(InstanceId, CFrame)> {
        let mut before = CFrame::IDENTITY;
        let mut poses = Vec::with_capacity(self.nodes.len());
        for (node, joint) in self.nodes.iter().zip(&self.joints) {
            let was = model.place(*joint, "Transform").unwrap_or(CFrame::IDENTITY);
            let turned = (before * node.seat).inverse() * node.frame;
            let turned = CFrame {
                position: was.position,
                ..turned
            };
            poses.push((*joint, JointPose::from_cframe(&turned).to_cframe()));
            before = node.frame;
        }
        poses
    }
}

/// The part or bone a chain starts at, if its root is one, a joint or an attachment on one.
fn named_root(model: &DataModel, links: &Links, root: InstanceId) -> Option<InstanceId> {
    if let Some(moved) = links.moved_by(root) {
        return Some(moved);
    }
    let mut id = root;
    while model.is_a(id, "Attachment") == Ok(true) && links.link_of(id).is_none() {
        id = model.parent(id).ok()??;
    }
    let has_place = model.is_a(id, "BasePart") == Ok(true) || links.link_of(id).is_some();
    has_place.then_some(id)
}

/// What a part or a bone hangs from in the end.
fn top(links: &Links, id: InstanceId) -> InstanceId {
    let mut id = id;
    for _ in 0..DEEPEST {
        match links.link_of(id) {
            Some(link) => id = link.above,
            None => break,
        }
    }
    id
}

impl Control {
    /// Turns the joints of a control's chain, and gives those it turned.
    fn solve(
        &mut self,
        model: &mut DataModel,
        links: &Links,
        control: InstanceId,
        dt: f64,
    ) -> Option<Vec<InstanceId>> {
        let read = model.read(control);
        if !read.flag("Enabled", true) {
            return None;
        }
        let target = links.world(model, read.instance("Target")?)?;
        let mut chain = Chain::read(model, links, control)?;
        let base = links.place(model, chain.above);
        if !(is_finite(&target) && is_finite(&base) && chain.is_finite()) {
            return None;
        }
        let kind = Kind::from_number(read.item("Type", 0));
        let offset = |name: &str| read.cframe(name).unwrap_or(CFrame::IDENTITY);
        let weight = read.number("Weight", 1.0).clamp(0.0, 1.0);
        // The offset of the end moves the point of it that is to be at the target.
        chain.tip = chain.tip * offset("EndEffectorOffset");
        let target = base.inverse() * target * offset("Offset");
        if !(is_finite(&target) && is_finite(&chain.tip)) {
            return None;
        }

        let last = chain.nodes.last()?.frame;
        let tip = last * chain.tip;
        let looks = kind == Kind::LookAt;
        let raw = if looks {
            CFrame::from_position(part_way_round(&tip, target.position, weight))
        } else {
            let goal = match kind {
                Kind::Position => CFrame {
                    position: target.position,
                    ..tip
                },
                Kind::Rotation => CFrame {
                    position: tip.position,
                    ..target
                },
                _ => target,
            };
            tip.lerp(&goal, f64::from(weight)) * chain.tip.inverse()
        };

        let time = f64::from(read.number("SmoothTime", 0.05));
        let of = (chain.above, looks);
        let aim = if time > 0.0 && time.is_finite() {
            let kept = self.smoothed.filter(|kept| kept.of == of);
            let mut smoothed = kept.unwrap_or_else(|| {
                // It sets out from where the animation has the end.
                let start = if looks {
                    CFrame::from_position(part_way_round(&tip, target.position, 0.0))
                } else {
                    last
                };
                Smoothed::at(of, &start)
            });
            smoothed.follow(&raw, time, dt);
            self.smoothed = Some(smoothed);
            smoothed.frame()
        } else {
            self.smoothed = Some(Smoothed::at(of, &raw));
            raw
        };
        if !(is_finite(&raw) && is_finite(&aim)) {
            self.smoothed = None;
            return None;
        }

        let pole = read.instance("Pole");
        let pole = pole.and_then(|pole| links.world(model, pole));
        let (root, end) = (*chain.moved.first()?, *chain.moved.last()?);
        let task = Task {
            goal: match kind {
                Kind::LookAt => Goal::Look(aim.position),
                Kind::Position => Goal::Point(aim.point_to_world(chain.tip.position)),
                _ => Goal::Frame(aim),
            },
            tip: chain.tip,
            pole: pole
                .map(|pole| base.point_to_object(pole.position))
                .filter(|pole| pole.iter().all(|n| n.is_finite())),
            limb: limb(model, root, end),
            weight,
        };
        solve(&mut chain.nodes, task);
        let poses = chain.poses(model);
        if !(chain.is_finite() && poses.iter().all(|(_, pose)| is_finite(pose))) {
            self.smoothed = None;
            return None;
        }
        for (joint, pose) in poses {
            // Fails only for a joint that is gone.
            let _ = model.place_quietly(joint, "Transform", pose);
        }
        self.aimed = Some([base * raw, base * aim]);
        Some(chain.joints)
    }
}

/// The point as far off as another that a frame looks at once it has turned so much of the
/// way to that.
fn part_way_round(from: &CFrame, to: [f32; 3], share: f32) -> [f32; 3] {
    let way = sub(to, from.position);
    let Some(wanted) = direction(way) else {
        return to;
    };
    if share >= 1.0 {
        return to;
    }
    let turn = CFrame::between_directions(from.look_vector(), wanted).to_quaternion();
    let part = slerp(JointPose::REST.rotation, turn, f64::from(share));
    let part = CFrame::from_quaternion([0.0; 3], part);
    let looks = part.vector_to_world(from.look_vector());
    add(from.position, scale(looks, length(way)))
}

impl Controls {
    /// Solves every control of the tree that is in a world, `dt` seconds after the last
    /// time: on each rig the lower `Priority` first, so that a higher one has the last word,
    /// and of two that are equal the earlier in the tree. Call it once the animations have
    /// posed the joints. With `only`, the controls of that `Animator` alone.
    ///
    /// A control with a property that is missing or names nothing of use does nothing.
    pub fn step(&mut self, model: &mut DataModel, dt: f64, only: Option<InstanceId>) {
        if only.is_none() {
            self.joints.clear();
            self.animators.clear();
        }
        if model.instances_of(CLASS).next().is_none() {
            if !self.of.is_empty() || !self.rigs.is_empty() {
                *self = Controls::default();
            }
            return;
        }
        // By rig: its animator and the controls it has.
        let mut rigs: BTreeMap<InstanceId, Vec<(InstanceId, InstanceId)>> = BTreeMap::new();
        for control in model.instances_of(CLASS) {
            let found = animator_of(model, control);
            if let Some((animator, rig)) = found {
                if only.is_none_or(|only| only == animator) {
                    rigs.entry(rig).or_default().push((control, animator));
                }
            }
        }
        if only.is_none() {
            self.rigs.retain(|rig, _| rigs.contains_key(rig));
            self.of.retain(|id, _| model.contains(*id));
            for control in self.of.values_mut() {
                control.is_solved = false;
            }
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        for (rig, controls) in rigs {
            let links = self.rigs.entry(rig).or_default();
            links.refresh(model, rig);
            let mut order: Vec<(i64, usize, InstanceId, InstanceId)> = controls
                .into_iter()
                .map(|(id, animator)| {
                    let at = links.controls.iter().position(|one| *one == id);
                    let priority = model.read(id).whole("Priority", 0);
                    (priority, at.unwrap_or(usize::MAX), id, animator)
                })
                .collect();
            order.sort_unstable();
            for (_, _, id, animator) in order {
                let control = self.of.entry(id).or_default();
                let solved = control.solve(model, links, id, dt);
                control.is_solved = solved.is_some();
                match solved {
                    Some(joints) => {
                        self.joints.extend(joints);
                        if !self.animators.contains(&animator) {
                            self.animators.push(animator);
                        }
                    }
                    // When it is on again it sets out from where the end then is.
                    None => control.smoothed = None,
                }
            }
        }
    }

    /// The joints that the last step turned, one that several controls did more than once.
    pub fn joints(&self) -> &[InstanceId] {
        &self.joints
    }

    /// The `Animator`s whose rigs the last step turned joints of.
    pub fn animators(&self) -> &[InstanceId] {
        &self.animators
    }

    /// Where a control last aimed its end effector's joint, or its look, in the world:
    /// before smoothing and after. `None` for one that never was solved.
    pub fn aimed(&self, control: InstanceId) -> Option<[CFrame; 2]> {
        self.of.get(&control)?.aimed
    }
}

/// The joints of a control's chain in the world, from its root's to its end effector's, as
/// they are posed now, and each seen from the one before, the first from the joint above it.
/// None for a control with no valid chain.
pub fn chain(model: &DataModel, control: InstanceId) -> Vec<[CFrame; 2]> {
    let found = || {
        let rig = match animator_of(model, control) {
            Some((_, rig)) => rig,
            // One whose rig is in no world yet still has a chain.
            None => {
                let mut above = model.read(control).instance("EndEffector")?;
                while model.is_a(above, "Model") != Ok(true) {
                    above = model.parent(above).ok()??;
                }
                above
            }
        };
        let mut links = Links::default();
        links.refresh(model, rig);
        let chain = Chain::read(model, &links, control)?;
        let places = chain.places(model, &links);
        let above = match links.link_of(chain.above) {
            Some(link) => {
                let end = links.ends(model, link.joint)[1];
                links.place(model, chain.above) * end
            }
            // What a bone hangs from, or the world for a part that hangs from no joint.
            None if model.is_a(chain.joints[0], links::BONE) == Ok(true) => {
                links.place(model, chain.above)
            }
            None => CFrame::IDENTITY,
        };
        let before = std::iter::once(above).chain(places.iter().copied());
        let local: Vec<CFrame> = before
            .zip(&places)
            .map(|(before, place)| before.inverse() * *place)
            .collect();
        Some(places.into_iter().zip(local).map(|(a, b)| [a, b]).collect())
    };
    found().unwrap_or_default()
}
