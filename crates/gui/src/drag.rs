//! Dragging an object about: what a `UIDragDetector` in it says, and the older
//! `Draggable`.
//!
//! How far a detector has moved its object, its `DragUDim2` and `DragRotation`, counts
//! from where the object was made, through every drag. The limits of its motion are
//! limits of that.

use std::rc::Rc;

use placewright_core::value::vector::{dot, length, sub};
use placewright_core::value::{UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};

use crate::input::{fire, Target};
use crate::solve::{lengths, padding, within};
use crate::style::{Dragging, Kind};
use crate::{turn, Carries, Fire, Gui, INSET};

/// What drags: the mouse, a finger, or something that is no pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hand {
    Mouse,
    Finger(u64),
    Choice,
}

/// An object being dragged.
#[derive(Clone, Debug)]
pub(crate) struct Haul {
    pub hand: Hand,
    object: InstanceId,
    detector: Option<InstanceId>,
    /// Where it was taken hold of, in its layer's pixels, and from its middle before it
    /// was turned.
    start: [f32; 2],
    grip: [f32; 2],
    /// Where the hand was last, in its layer's pixels.
    now: [f32; 2],
    /// What its `Position` and `Rotation` were, and how far the detector had moved it.
    position: UDim2,
    rotation: f32,
    moved: UDim2,
    turned: f32,
    /// The hand's angle about the middle when last seen, and how far it has gone round.
    angle: f32,
    round: f32,
    /// Whether all of it is kept in its bounds by now.
    whole: bool,
}

/// Motion a script is to have its say on before it is made: a `UIDragDetector` with
/// functions of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub detector: InstanceId,
    /// Where the hand is, as signals tell it.
    pub input: [f32; 2],
    /// Where the detector would put the object, in its `DragSpace` and as its
    /// `DragRelativity` says.
    pub position: UDim2,
    pub rotation: f32,
}

fn both(x: UDim2, y: UDim2, f: impl Fn(UDim, UDim) -> UDim) -> UDim2 {
    UDim2 {
        x: f(x.x, y.x),
        y: f(x.y, y.y),
    }
}

fn plus(a: UDim2, b: UDim2) -> UDim2 {
    both(a, b, |a, b| UDim {
        scale: a.scale + b.scale,
        offset: a.offset.saturating_add(b.offset),
    })
}

fn minus(a: UDim2, b: UDim2) -> UDim2 {
    both(a, b, |a, b| UDim {
        scale: a.scale - b.scale,
        offset: a.offset.saturating_sub(b.offset),
    })
}

fn pixels(offset: [f32; 2]) -> UDim2 {
    let [x, y] = offset.map(|n| UDim {
        scale: 0.0,
        offset: n.round() as i32,
    });
    UDim2 { x, y }
}

fn share(part: [f32; 2], room: [f32; 2]) -> UDim2 {
    let [x, y] = [0, 1].map(|axis| UDim {
        scale: if room[axis] > 0.0 {
            part[axis] / room[axis]
        } else {
            0.0
        },
        offset: 0,
    });
    UDim2 { x, y }
}

/// The shortest way from one angle to another, in degrees.
fn way(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// What a detector's motion is measured in.
#[derive(Clone, Copy, Debug)]
struct Frame {
    /// The turn of the space `DragUDim2` is in, and of the one `Position` is in.
    space: f32,
    parent: f32,
    /// The room `Position` is a share of, and the scale of its pixels.
    room: [f32; 2],
    scale: f32,
}

impl Frame {
    fn length(&self, area: UDim2) -> [f32; 2] {
        lengths(area, self.room, self.scale)
    }
}

impl Gui {
    /// The room the objects in a node have, the scale of their pixels and the turn of
    /// what they are in.
    fn room_in(&self, index: usize) -> ([f32; 2], f32, f32) {
        let node = self.tree.get(index);
        let mut size = node.place.size;
        if node.canvas.window != [0.0; 2] {
            size = [0, 1].map(|axis| node.canvas.window[axis].max(node.canvas.canvas[axis]));
        }
        let edges = padding(&node.parts, size, node.place.scale);
        (within(size, edges), node.place.scale, node.place.rotation)
    }

    fn frame_of(&self, index: usize, detector: Option<&Dragging>) -> Frame {
        let owner = self.tree.owner(index);
        let (room, scale, parent) = owner.map_or(([1.0; 2], 1.0, 0.0), |up| self.room_in(up));
        let reference = detector
            .and_then(|drag| self.tree.find(drag.reference?))
            .map(|index| self.tree.get(index).place.rotation);
        Frame {
            space: reference.unwrap_or(parent),
            parent,
            room,
            scale,
        }
    }

    fn detector(&self, id: InstanceId) -> Option<(usize, Rc<Dragging>)> {
        let owner = self.tree.owner(self.tree.find(id)?)?;
        let drag = self.tree.get(owner).parts.drag.clone()?;
        (drag.id == id).then_some((owner, drag))
    }

    /// The uppermost of the targets under a press that it can drag. As in Studio:
    ///
    /// - The mouse is stopped by a button or a text box, whatever its `Active`. Anything
    ///   else that is `Active` stops it only from what is in the layers below its own.
    /// - A finger is stopped by what is `Active`, whatever it is, and by a frame that has
    ///   somewhere to scroll, which scrolls instead.
    /// - `InputSink` stops neither, and what is not `Interactable` is as if not there.
    /// - The older `Draggable` does nothing on what is not `Active`.
    pub(crate) fn draggable(&self, targets: &[Target], by_finger: bool) -> Option<usize> {
        let mut shut_below = None;
        for target in targets {
            let at = target.index;
            let object = self.tree.object(at)?;
            let node = self.tree.get(at);
            if shut_below.is_some_and(|layer| layer != node.layer) {
                return None;
            }
            let drag = node.parts.drag.as_ref().is_some_and(|drag| drag.enabled);
            if object.interactable && (drag || object.draggable && object.active) {
                return Some(at);
            }
            if by_finger && object.scroll.is_some() && node.canvas.reach() != [0.0; 2] {
                return None;
            }
            if !object.interactable {
                continue;
            }
            if by_finger {
                if object.active {
                    return None;
                }
            } else if matches!(object.kind, Kind::Button | Kind::Box) {
                return None;
            } else if object.active {
                shut_below = Some(node.layer);
            }
        }
        None
    }

    /// Whether a hand is dragging something.
    pub(crate) fn hauls(&self, hand: Hand) -> bool {
        self.input.hauls.iter().any(|haul| haul.hand == hand)
    }

    /// The layer of what a hand drags.
    pub(crate) fn haul_layer(&self, hand: Hand) -> Option<usize> {
        let haul = self.input.hauls.iter().find(|haul| haul.hand == hand)?;
        Some(self.tree.get(self.tree.find(haul.object)?).layer)
    }

    /// A hand takes hold of an object at a point of its layer. `told` is the point as
    /// signals tell it.
    pub(crate) fn take_hold(
        &mut self,
        hand: Hand,
        index: usize,
        point: [f32; 2],
        told: [f32; 2],
        fires: &mut Vec<Fire>,
    ) {
        let node = self.tree.get(index);
        let Some(object) = self.tree.object(index) else {
            return;
        };
        let drag = node.parts.drag.clone().filter(|drag| drag.enabled);
        let centre = node.place.centre();
        let arm = sub(point, centre);
        let (moved, turned) = drag
            .as_ref()
            .map_or((UDim2::default(), 0.0), |drag| (drag.moved, drag.turned));
        let haul = Haul {
            hand,
            object: node.id,
            detector: drag.as_ref().map(|drag| drag.id),
            start: point,
            grip: turn(arm, [0.0; 2], -node.place.rotation),
            now: point,
            position: object.position,
            rotation: object.rotation,
            moved,
            turned,
            angle: arm[1].atan2(arm[0]).to_degrees(),
            round: 0.0,
            whole: drag.as_ref().is_some_and(|drag| drag.bounding == 1),
        };
        match &drag {
            Some(drag) => fires.push(fire(drag.id, "DragStart", Carries::Point(told))),
            None => fires.push(fire(node.id, "DragBegin", Carries::Nothing)),
        }
        self.input.hauls.retain(|haul| haul.hand != hand);
        self.input.hauls.push(haul);
    }

    /// The hand moved to a point of the layer.
    pub(crate) fn haul_to(
        &mut self,
        model: &mut DataModel,
        hand: Hand,
        point: [f32; 2],
        told: [f32; 2],
        fires: &mut Vec<Fire>,
    ) {
        let Some(nth) = self.input.hauls.iter().position(|haul| haul.hand == hand) else {
            return;
        };
        let mut haul = self.input.hauls[nth].clone();
        haul.now = point;
        let Some(index) = self.tree.find(haul.object) else {
            self.input.hauls.remove(nth);
            return;
        };
        let drag = self.tree.get(index).parts.drag.clone();
        let drag = drag.filter(|drag| Some(drag.id) == haul.detector);
        if haul.detector.is_some() && drag.is_none() {
            self.input.hauls.remove(nth);
            return;
        }
        let frame = self.frame_of(index, drag.as_deref());
        // About the middle of what it turns with.
        let arm = sub(point, self.tree.get(index).place.centre());
        if length(arm) > 1.0 {
            let angle = arm[1].atan2(arm[0]).to_degrees();
            haul.round += way(haul.angle, angle);
            haul.angle = angle;
        }
        let Some(drag) = drag else {
            let by = turn(sub(point, haul.start), [0.0; 2], -frame.parent);
            let to = plus(haul.position, pixels(by.map(|n| n / frame.scale.max(1e-6))));
            self.input.hauls[nth] = haul;
            let _ = model.set(self.tree.get(index).id, "Position", Value::UDim2(to));
            return;
        };
        fires.push(fire(drag.id, "DragContinue", Carries::Point(told)));
        let by = turn(sub(point, haul.start), [0.0; 2], -frame.space);
        let (moved, turned) = self.motion(&haul, &drag, &frame, by);
        let scripted = drag.style == 3 || self.input.scripted.contains(&drag.id);
        self.input.hauls[nth] = haul;
        if scripted {
            let (position, rotation) = self.tell_motion(index, &drag, &frame, moved, turned);
            self.input
                .proposals
                .retain(|proposal| proposal.detector != drag.id);
            self.input.proposals.push(Proposal {
                detector: drag.id,
                input: told,
                position,
                rotation,
            });
        } else {
            self.make_motion(model, nth, index, &drag, &frame, moved, turned);
        }
    }

    /// The hand let go, or was taken away.
    pub(crate) fn let_loose(&mut self, hand: Hand, told: [f32; 2], fires: &mut Vec<Fire>) {
        let Some(nth) = self.input.hauls.iter().position(|haul| haul.hand == hand) else {
            return;
        };
        let haul = self.input.hauls.remove(nth);
        match haul.detector {
            Some(detector) => fires.push(fire(detector, "DragEnd", Carries::Point(told))),
            None => fires.push(fire(haul.object, "DragStopped", Carries::Point(told))),
        }
    }

    /// How far a hand that came `by` so many pixels, in the detector's space, moves and
    /// turns the object in all, within the detector's limits.
    fn motion(&self, haul: &Haul, drag: &Dragging, frame: &Frame, by: [f32; 2]) -> ([f32; 2], f32) {
        let before = frame.length(haul.moved);
        let [least, most] = drag.reach.map(|area| frame.length(area));
        match drag.style {
            0 => {
                let to = [0, 1].map(|axis| {
                    let to = before[axis] + by[axis];
                    if most[axis] > least[axis] {
                        to.clamp(least[axis], most[axis])
                    } else {
                        to
                    }
                });
                (to, haul.turned)
            }
            1 => {
                let long = length(drag.axis);
                if long < 1e-6 {
                    return (before, haul.turned);
                }
                let axis = drag.axis.map(|n| n / long);
                let mut along = dot(by, axis);
                for n in [0, 1] {
                    if most[n] > least[n] && axis[n].abs() > 1e-4 {
                        let ends = [least[n], most[n]].map(|end| (end - before[n]) / axis[n]);
                        along = along.clamp(ends[0].min(ends[1]), ends[0].max(ends[1]));
                    }
                }
                ([0, 1].map(|n| before[n] + axis[n] * along), haul.turned)
            }
            2 => {
                let [least, most] = drag.angles;
                let to = haul.turned + haul.round;
                let to = if most > least {
                    to.clamp(least, most)
                } else {
                    to
                };
                (before, to)
            }
            _ => (before, haul.turned),
        }
    }

    /// Moves and turns the object so far in all, kept within its bounds, or only tells
    /// how far it would.
    #[allow(clippy::too_many_arguments)]
    fn make_motion(
        &mut self,
        model: &mut DataModel,
        nth: usize,
        index: usize,
        drag: &Dragging,
        frame: &Frame,
        moved: [f32; 2],
        turned: f32,
    ) {
        let mut haul = self.input.hauls[nth].clone();
        let Some((moved, turned)) = self.bound(&mut haul, index, drag, frame, moved, turned) else {
            return;
        };
        let before = frame.length(haul.moved);
        let step = sub(moved, before);
        let by_share = matches!(drag.response, 1 | 3);
        // Kept to whole pixels, where it is moved by them.
        let form = |way: [f32; 2]| {
            if by_share {
                share(way, frame.room)
            } else {
                pixels(way.map(|n| n / frame.scale.max(1e-6)))
            }
        };
        let total = plus(haul.moved, form(step));
        let local = turn(step, [0.0; 2], frame.space - frame.parent);
        self.input.hauls[nth] = haul.clone();
        let object = self.tree.get(index).id;
        let _ = model.set(drag.id, "DragUDim2", Value::UDim2(total));
        let _ = model.set(drag.id, "DragRotation", Value::Number(f64::from(turned)));
        if drag.response <= 1 {
            let to = plus(haul.position, form(local));
            let _ = model.set(object, "Position", Value::UDim2(to));
            let to = haul.rotation + (turned - haul.turned);
            let _ = model.set(object, "Rotation", Value::Number(f64::from(to)));
        }
        self.follow(model);
        // That was the drag, and no script moving the object.
        self.tree.nudged.retain(|(id, ..)| *id != drag.id);
    }

    /// The nearest motion that keeps the object in its bounds. None if none does.
    fn bound(
        &self,
        haul: &mut Haul,
        index: usize,
        drag: &Dragging,
        frame: &Frame,
        moved: [f32; 2],
        turned: f32,
    ) -> Option<([f32; 2], f32)> {
        let Some(bounds) = drag.bounds.and_then(|id| self.tree.find(id)) else {
            return Some((moved, turned));
        };
        let bounds = self.tree.get(bounds).place;
        let place = self.tree.get(index).place;
        let object = self.tree.object(index)?;
        // Where its middle and its turn come to be. It is laid out as of the last frame.
        let now = frame.length(drag.moved);
        let centre = add(place.centre(), turn(sub(moved, now), [0.0; 2], frame.space));
        let turns = place.rotation - object.rotation + haul.rotation + (turned - haul.turned);
        let half = place.size.map(|n| n / 2.0);
        // In the bounds' own turn: how far each way it reaches from a middle.
        let own = |point: [f32; 2]| {
            sub(
                turn(point, bounds.centre(), -bounds.rotation),
                bounds.position,
            )
        };
        // How far each way it reaches with its middle there and turned so.
        let edges = |centre: [f32; 2], turns: f32| {
            let middle = own(centre);
            let (sin, cos) = (turns - bounds.rotation).to_radians().sin_cos();
            let wide = [
                half[0] * cos.abs() + half[1] * sin.abs(),
                half[0] * sin.abs() + half[1] * cos.abs(),
            ];
            (sub(middle, wide), add(middle, wide))
        };
        let fits = |(least, most): ([f32; 2], [f32; 2])| {
            [0, 1]
                .iter()
                .all(|n| least[*n] >= -0.5 && most[*n] <= bounds.size[*n] + 0.5)
        };
        let all = edges(centre, turns);
        if drag.bounding == 0 && (fits(all) || fits(edges(place.centre(), place.rotation))) {
            haul.whole = true;
        }
        let (least, most) = if haul.whole {
            all
        } else {
            let grip = turn(haul.grip, [0.0; 2], turns - bounds.rotation);
            let held = add(own(centre), grip);
            (held, held)
        };
        let back = [0, 1].map(|axis| {
            if least[axis] < 0.0 {
                -least[axis]
            } else {
                (bounds.size[axis] - most[axis]).min(0.0)
            }
        });
        if back == [0.0; 2] {
            return Some((moved, turned));
        }
        if drag.style == 2 {
            // It cannot be turned out of them.
            return None;
        }
        let back = turn(back, [0.0; 2], bounds.rotation - frame.space);
        if drag.style != 1 {
            return Some((add(moved, back), turned));
        }
        let long = length(drag.axis).max(1e-6);
        let axis = drag.axis.map(|n| n / long);
        let along = [0, 1]
            .into_iter()
            .filter(|n| axis[*n].abs() > 1e-3)
            .map(|n| back[n] / axis[n])
            .fold(0.0_f32, |a, b| if b.abs() > a.abs() { b } else { a });
        Some((add(moved, axis.map(|n| n * along)), turned))
    }

    /// Where the space scripts are told of motion in starts, and its turn.
    fn space_of(&self, index: usize, drag: &Dragging, space: u32) -> ([f32; 2], f32) {
        let layer = self.tree.get(index).layer;
        let reference = drag.reference.and_then(|id| self.tree.find(id));
        match (space, reference) {
            (1, _) => (self.tree.get(layer).place.position, 0.0),
            (2, Some(reference)) => {
                let place = self.tree.get(reference).place;
                (place.centre(), place.rotation)
            }
            _ => {
                let up = self.tree.owner(index).unwrap_or(layer);
                let place = self.tree.get(up).place;
                (place.position, place.rotation)
            }
        }
    }

    /// Motion as a script is told of it: in pixels of the detector's space, where the
    /// object would be or how far it would go from where it is.
    fn tell_motion(
        &self,
        index: usize,
        drag: &Dragging,
        frame: &Frame,
        moved: [f32; 2],
        turned: f32,
    ) -> (UDim2, f32) {
        let (origin, turns) = self.space_of(index, drag, drag.space);
        let place = self.tree.get(index).place;
        let step = turn(
            sub(moved, frame.length(drag.moved)),
            [0.0; 2],
            frame.space - turns,
        );
        let about = turned - drag.turned;
        if drag.relative {
            return (pixels(step), about);
        }
        let anchor = self.anchor_point(index);
        let from = turn(sub(anchor, origin), [0.0; 2], -turns);
        (pixels(add(from, step)), place.rotation - turns + about)
    }

    /// The point of an object its `Position` puts in place, in its layer's pixels.
    fn anchor_point(&self, index: usize) -> [f32; 2] {
        let place = self.tree.get(index).place;
        let anchor = self.tree.object(index).map_or([0.0; 2], |o| o.anchor);
        let (corner, size) = (place.corner(), place.signed_size());
        [0, 1].map(|axis| corner[axis] + anchor[axis] * size[axis])
    }

    /// Marks a detector as one whose motion scripts have their say on: from then on it
    /// is not made but handed over by [`take_proposals`](Self::take_proposals). One with
    /// the `Scriptable` style always is.
    pub fn set_scripted_drag(&mut self, detector: InstanceId, scripted: bool) {
        self.input.scripted.retain(|id| *id != detector);
        if scripted {
            self.input.scripted.push(detector);
        }
    }

    /// The motion scripts are to have their say on, since the last call.
    pub fn take_proposals(&mut self) -> Vec<Proposal> {
        std::mem::take(&mut self.input.proposals)
    }

    /// Makes a motion a script settled on, given as a [`Proposal`] is, unless the script
    /// says it is in another relativity or space.
    pub fn make_proposed(
        &mut self,
        model: &mut DataModel,
        proposal: &Proposal,
        relative: Option<bool>,
        space: Option<u32>,
    ) {
        self.follow(model);
        let Some((index, drag)) = self.detector(proposal.detector) else {
            return;
        };
        let held = |haul: &Haul| haul.detector == Some(proposal.detector);
        let Some(nth) = self.input.hauls.iter().position(held) else {
            return;
        };
        let frame = self.frame_of(index, Some(&drag));
        let (origin, turns) = self.space_of(index, &drag, space.unwrap_or(drag.space));
        let to = lengths(proposal.position, frame.room, 1.0);
        let place = self.tree.get(index).place;
        let (step, about) = if relative.unwrap_or(drag.relative) {
            (to, proposal.rotation)
        } else {
            let anchor = self.anchor_point(index);
            let from = turn(sub(anchor, origin), [0.0; 2], -turns);
            (sub(to, from), proposal.rotation - (place.rotation - turns))
        };
        let step = turn(step, [0.0; 2], turns - frame.space);
        let moved = add(frame.length(drag.moved), step);
        self.make_motion(model, nth, index, &drag, &frame, moved, drag.turned + about);
    }

    /// Moves the objects whose detectors a script moved: one writes `DragUDim2` or
    /// `DragRotation` while nothing drags it.
    pub(crate) fn follow_nudges(&mut self, model: &mut DataModel) {
        for (id, moved, turned) in std::mem::take(&mut self.tree.nudged) {
            let Some((index, drag)) = self.detector(id) else {
                continue;
            };
            let dragged = self
                .input
                .hauls
                .iter()
                .any(|haul| haul.detector == Some(id));
            let Some(object) = self.tree.object(index).filter(|_| !dragged) else {
                continue;
            };
            let frame = self.frame_of(index, Some(&drag));
            let by = minus(drag.moved, moved);
            let by = if frame.space == frame.parent {
                by
            } else {
                let way = turn(frame.length(by), [0.0; 2], frame.space - frame.parent);
                pixels(way.map(|n| n / frame.scale.max(1e-6)))
            };
            let (position, rotation) = (object.position, object.rotation);
            let object = self.tree.get(index).id;
            let _ = model.set(object, "Position", Value::UDim2(plus(position, by)));
            let to = f64::from(rotation + drag.turned - turned);
            let _ = model.set(object, "Rotation", Value::Number(to));
            self.follow(model);
        }
    }

    /// Where a detector's motion is measured from, and how that is turned: what
    /// `GetReferencePosition` and `GetReferenceRotation` tell.
    pub fn drag_reference(&self, detector: InstanceId) -> Option<(UDim2, f32)> {
        let (index, drag) = self.detector(detector)?;
        let reference = drag.reference.and_then(|id| self.tree.find(id));
        let up = self
            .tree
            .owner(index)
            .filter(|up| self.tree.object(*up).is_some());
        let place = self.tree.get(reference.or(up).unwrap_or(index)).place;
        Some((pixels(place.position), place.rotation))
    }

    /// The cursor of the detector the mouse drags with or is over, if it has its own.
    pub fn drag_cursor(&self) -> Option<Rc<str>> {
        let dragged = self
            .input
            .hauls
            .iter()
            .find(|haul| haul.hand == Hand::Mouse);
        if let Some(haul) = dragged {
            let (_, drag) = self.detector(haul.detector?)?;
            return drag.cursors[1].clone().or_else(|| drag.cursors[0].clone());
        }
        let mut index = self.tree.find(*self.input.over.first()?);
        while let Some(at) = index {
            if let Some(drag) = &self.tree.get(at).parts.drag {
                return drag.cursors[0].clone().filter(|_| drag.enabled);
            }
            index = self.tree.owner(at);
        }
        None
    }

    /// Moves what is selected without a pointer, `push` of its detector's speed each
    /// way for `seconds`: across and down, from -1 to 1. The first such push takes hold
    /// of it, and [`rest_choice`](Self::rest_choice) lets go. Says whether it can be
    /// dragged.
    pub fn push_choice(
        &mut self,
        model: &mut DataModel,
        id: InstanceId,
        push: [f32; 2],
        seconds: f32,
    ) -> (bool, Vec<Fire>) {
        let mut fires = Vec::new();
        let Some(index) = self.tree.find(id) else {
            return (false, fires);
        };
        let Some(drag) = self.tree.get(index).parts.drag.clone() else {
            return (false, fires);
        };
        if !drag.enabled || !model.read(drag.id).flag("Selectable", true) {
            return (false, fires);
        }
        let centre = self.tree.get(index).place.centre();
        if !self.hauls(Hand::Choice) {
            // A turn is made by a hand going round, from its right.
            let at = if drag.style == 2 {
                [centre[0] + 100.0, centre[1]]
            } else {
                centre
            };
            self.take_hold(Hand::Choice, index, at, at, &mut fires);
        }
        let held = self
            .input
            .hauls
            .iter()
            .find(|haul| haul.hand == Hand::Choice);
        let Some(now) = held.map(|haul| haul.now) else {
            return (true, fires);
        };
        let to = if drag.style == 2 {
            let by = (push[0] * drag.turn_speed * seconds).clamp(-179.0, 179.0);
            turn(now, centre, by)
        } else {
            let size = self.tree.layer(self.tree.get(index).layer).size;
            let sides = match drag.speed_by {
                1 => [size[0]; 2],
                2 => [size[1]; 2],
                _ => size,
            };
            let speed = lengths(drag.speed, sides, 1.0).map(|n| n.max(0.0));
            [0, 1].map(|axis| now[axis] + push[axis] * speed[axis] * seconds)
        };
        self.haul_to(model, Hand::Choice, to, to, &mut fires);
        (true, fires)
    }

    /// Lets go of what [`push_choice`](Self::push_choice) moved.
    pub fn rest_choice(&mut self) -> Vec<Fire> {
        let mut fires = Vec::new();
        let held = |haul: &&Haul| haul.hand == Hand::Choice;
        if let Some(now) = self.input.hauls.iter().find(held).map(|haul| haul.now) {
            self.let_loose(Hand::Choice, now, &mut fires);
        }
        fires
    }
}

/// A point as signals tell it: from below the top bar.
pub(crate) fn told(pixel: [f32; 2]) -> [f32; 2] {
    [pixel[0], pixel[1] - INSET]
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}
