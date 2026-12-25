//! A `DragDetector` moving what it is in, on whichever side does the moving.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use placewright_core::ownership::{Ownership, Wish};
use placewright_core::value::vector::{add, cross, dot, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::world::{Impulse, PartWorld};
use placewright_core::{constraint, model, DataModel, InstanceId, Value};

use crate::motion::{turned_about, twist, Motion, Ray, Way};
use crate::{player_value, ray_value, stage, Model};

/// Changes a motion a detector proposes, as its frame of reference sees it.
pub type Constrain = Rc<dyn Fn(CFrame) -> CFrame>;
/// Says where in the world the pivot goes for a cursor's ray, or that it stays.
pub type Styled = Rc<dyn Fn(Ray) -> Option<CFrame>>;
/// Says whether a player may drag a part.
pub type Permit = Rc<dyn Fn(Option<InstanceId>, InstanceId) -> bool>;

/// What scripts of this side gave a detector.
#[derive(Default)]
pub struct Functions {
    /// Each with its number and its priority, in the order they are called.
    constraints: RefCell<Vec<(u64, i64, Constrain)>>,
    given: Cell<u64>,
    style: RefCell<Option<Styled>>,
    permit: RefCell<Option<Permit>>,
    restart: Cell<bool>,
}

impl Functions {
    pub fn of(model: &DataModel, detector: InstanceId) -> Rc<Functions> {
        model.attached(detector).unwrap_or_default()
    }

    /// `DragDetector:AddConstraintFunction`. Those of a lower priority are asked first,
    /// and of one priority the first given. Returns what
    /// [`remove_constraint`](Self::remove_constraint) takes.
    pub fn add_constraint(&self, priority: i64, function: Constrain) -> u64 {
        let number = self.given.get();
        self.given.set(number + 1);
        let mut all = self.constraints.borrow_mut();
        let at = all.partition_point(|(_, other, _)| *other <= priority);
        all.insert(at, (number, priority, function));
        number
    }

    pub fn remove_constraint(&self, number: u64) {
        self.constraints.borrow_mut().retain(|(n, ..)| *n != number);
    }

    /// Whether the function of that number is still asked.
    pub fn has_constraint(&self, number: u64) -> bool {
        self.constraints.borrow().iter().any(|(n, ..)| *n == number)
    }

    /// `DragDetector:SetDragStyleFunction`.
    pub fn set_style(&self, function: Option<Styled>) {
        *self.style.borrow_mut() = function;
    }

    /// `DragDetector:SetPermissionPolicyFunction`.
    pub fn set_permit(&self, function: Option<Permit>) {
        *self.permit.borrow_mut() = function;
    }
}

/// `DragDetector:RestartDrag`: what drags with the detector starts anew from where it is.
pub fn restart(model: &DataModel, detector: InstanceId) {
    Functions::of(model, detector).restart.set(true);
}

/// The `DragDetectorDragStyle` items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Line,
    Plane,
    PlaneOrLine,
    LineOrPlane,
    View,
    Turn,
    Ball,
    Scriptable,
}

/// What drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Mouse = 0,
    Touch = 1,
    Gamepad = 2,
}

fn style(model: &DataModel, detector: InstanceId, hand: Hand) -> Style {
    match model.read(detector).item("DragStyle", 1) {
        0 => Style::Line,
        2 => Style::PlaneOrLine,
        3 => Style::LineOrPlane,
        4 => Style::View,
        5 => Style::Turn,
        6 => Style::Ball,
        7 => Style::Scriptable,
        8 if hand != Hand::Touch => Style::PlaneOrLine,
        _ => Style::Plane,
    }
}

/// What a detector moves: the part or the model it is in, or the part taken hold of if
/// it is in neither.
fn moved_by(model: &DataModel, detector: InstanceId, part: InstanceId) -> InstanceId {
    let holder = model.parent(detector).ok().flatten();
    holder
        .filter(|holder| {
            let read = model.read(*holder);
            read.is("BasePart") || read.is("Model")
        })
        .unwrap_or(part)
}

/// The frame a detector's `ReferenceInstance` gives, if it names something with one.
fn named_frame(model: &DataModel, detector: InstanceId) -> Option<CFrame> {
    let named = model.read(model.read(detector).instance("ReferenceInstance")?);
    let has = named.is("PVInstance") || named.is("Attachment");
    has.then(|| reference_frame(model, detector))
}

/// `DragDetector:GetReferenceFrame`: that of its `ReferenceInstance`, or the pivot of what
/// it is in.
pub fn reference_frame(model: &DataModel, detector: InstanceId) -> CFrame {
    constraint::drag_frame(model, detector)
}

/// Where a player takes hold, and with what.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub player: Option<InstanceId>,
    pub detector: InstanceId,
    pub part: InstanceId,
    pub hand: Hand,
    pub hit: CFrame,
    pub now: Cursor,
}

/// Where the cursor points, from where, and whether the other way of moving is chosen.
#[derive(Clone, Copy, Debug)]
pub struct Cursor {
    pub ray: Ray,
    pub view: CFrame,
    pub switched: bool,
}

/// A thing being moved by a player.
pub struct Drag {
    pub start: Start,
    object: InstanceId,
    /// The frame it had when the drag began.
    first: CFrame,
    motion: Motion,
    way: Option<Way>,
    now: Cursor,
    /// Where the pivot goes, if anything says.
    target: Option<CFrame>,
    /// The point held, as the part held sees it.
    held: [f32; 3],
    /// The parts that were loose and are anchored for as long as it lasts.
    anchored: Vec<InstanceId>,
    /// Who was to simulate the part.
    wish: Option<Wish>,
}

/// Whether a player may drag a part with a detector.
pub fn permits(
    model: &Model,
    player: Option<InstanceId>,
    detector: InstanceId,
    part: InstanceId,
) -> bool {
    let permit = {
        let model = model.borrow();
        match model.read(detector).item("PermissionPolicy", 1) {
            0 => return false,
            2 => Functions::of(&model, detector).permit.borrow().clone(),
            _ => return true,
        }
    };
    // Without a function nothing says no.
    permit.is_none_or(|permit| permit(player, part))
}

pub fn fire_start(model: &mut DataModel, start: &Start) {
    let args = [
        player_value(start.player),
        ray_value(start.now.ray),
        Value::CFrame(start.now.view),
        Value::CFrame(start.hit),
        Value::Instance(Some(start.part)),
        Value::Nil,
        Value::Bool(start.now.switched),
    ];
    model.fire_named(start.detector, "DragStart", &args);
}

pub fn fire_continue(
    model: &mut DataModel,
    player: Option<InstanceId>,
    detector: InstanceId,
    now: &Cursor,
) {
    let args = [
        player_value(player),
        ray_value(now.ray),
        Value::CFrame(now.view),
        Value::Nil,
        Value::Bool(now.switched),
    ];
    model.fire_named(detector, "DragContinue", &args);
}

pub fn fire_end(model: &mut DataModel, player: Option<InstanceId>, detector: InstanceId) {
    model.fire_named(detector, "DragEnd", &[player_value(player)]);
}

impl Drag {
    /// Takes hold.
    pub fn begin(model: &mut DataModel, start: Start) -> Drag {
        let object = moved_by(model, start.detector, start.part);
        let pivot = model::pivot(model, object);
        let at = model.read(start.part).cframe("CFrame").unwrap_or(pivot);
        let mut drag = Drag {
            start,
            object,
            first: pivot,
            motion: Motion::new(pivot, start.hit.position),
            way: None,
            now: start.now,
            target: None,
            held: at.point_to_object(start.hit.position),
            anchored: Vec::new(),
            wish: None,
        };
        let loose = |id: &InstanceId| !model.read(*id).flag("Anchored", false);
        let geometric = model.read(start.detector).item("ResponseStyle", 1) == 0;
        if geometric {
            let parts = model::parts(model, object);
            drag.anchored = parts.into_iter().filter(loose).collect();
        } else if loose(&start.part) {
            if let Some(owners) = Ownership::of(model) {
                drag.wish = Some(owners.wish([&start.part]));
                owners.ask(start.part, Wish::Server);
            }
        }
        for part in &drag.anchored {
            let _ = model.set(*part, "Anchored", Value::Bool(true));
        }
        drag
    }

    /// Lets go.
    pub fn end(self, model: &mut DataModel) {
        for part in self.anchored {
            if model.contains(part) {
                let _ = model.set(part, "Anchored", Value::Bool(false));
            }
        }
        if let (Some(owners), Some(wish)) = (Ownership::of(model), self.wish) {
            if model.contains(self.start.part) {
                owners.ask(self.start.part, wish);
            }
        }
    }

    /// Whether what is dragged, the detector and the player are all still there.
    pub fn is_live(&self, model: &DataModel) -> bool {
        let Start {
            player,
            detector,
            part,
            ..
        } = self.start;
        let all = [Some(detector), Some(part), Some(self.object), player];
        all.into_iter().flatten().all(|id| model.contains(id))
            && model.parent(detector).is_ok_and(|parent| parent.is_some())
            && model.read(detector).flag("Enabled", true)
    }

    fn way(&self, model: &DataModel, frame: &CFrame) -> Way {
        let read = model.read(self.start.detector);
        let axes = CFrame::from_orientation(read.vector("Orientation").unwrap_or_default());
        let axis = frame.vector_to_world(axes.right_vector());
        let other = self.now.switched;
        match style(model, self.start.detector, self.start.hand) {
            Style::Line => Way::Line(axis),
            Style::Plane | Style::Scriptable => Way::Plane(axis),
            Style::PlaneOrLine if other => Way::Line(axis),
            Style::PlaneOrLine => Way::Plane(axis),
            Style::LineOrPlane if other => Way::Plane(axis),
            Style::LineOrPlane => Way::Line(axis),
            Style::View => Way::View,
            Style::Turn => Way::Turn(axis),
            Style::Ball => Way::Ball {
                roll: read.number("TrackballRollFactor", 1.0).clamp(0.0, 1.0),
                pull: read
                    .number("TrackballRadialPullFactor", 1.0)
                    .clamp(0.0, 1.0),
            },
        }
    }

    /// Follows the cursor to where it is now: works out the motion, has the scripts'
    /// functions change it, tells `DragFrame` of it, and moves what is moved without
    /// force. Nothing may be borrowed.
    pub fn follow(&mut self, model: &Model, now: Cursor) {
        self.now = now;
        let detector = self.start.detector;
        let (frame, functions) = {
            let model = model.borrow();
            let functions = Functions::of(&model, detector);
            if functions.restart.replace(false) {
                let pivot = model::pivot(&model, self.object);
                self.first = pivot;
                self.motion.grip_anew(pivot);
                self.way = None;
            }
            let named = named_frame(&model, detector);
            (named.unwrap_or(self.first), functions)
        };
        let scripted = {
            let model = model.borrow();
            style(&model, detector, self.start.hand) == Style::Scriptable
        };
        let mut seen = if scripted {
            let style = functions.style.borrow().clone();
            let Some(wanted) = style.and_then(|style| style(now.ray)) else {
                return;
            };
            let seen = frame.inverse().times(&wanted);
            self.kept_near(&model.borrow(), seen)
        } else {
            self.propose(&model.borrow(), &frame)
        };
        let constraints: Vec<Constrain> = {
            let all = functions.constraints.borrow();
            all.iter().map(|(.., each)| Rc::clone(each)).collect()
        };
        for constrain in constraints {
            seen = constrain(seen);
        }
        let target = frame.times(&seen);
        self.target = Some(target);
        let mut model = model.borrow_mut();
        if !self.is_live(&model) {
            return;
        }
        let _ = model.set_unchecked(detector, "DragFrame", Value::CFrame(seen));
        if self.moves_at_once(&model) {
            let world = stage(&model).world.borrow().clone();
            place(&mut model, world.as_deref(), self.object, target);
        }
    }

    /// The motion the style says, within the limits, as the frame of reference sees it.
    fn propose(&mut self, model: &DataModel, frame: &CFrame) -> CFrame {
        let way = self.way(model, frame);
        let same = |old: Way| std::mem::discriminant(&old) == std::mem::discriminant(&way);
        if self.way.is_some_and(|old| !same(old)) {
            let from = self.target.unwrap_or(self.motion.wanted);
            self.motion.grip_anew(from);
        }
        self.way = Some(way);
        self.motion.follow(way, self.now.ray, &self.now.view);
        let mut wanted = self.motion.wanted;
        if let Way::Turn(axis) = way {
            let read = model.read(self.start.detector);
            let [low, high] = ["MinDragAngle", "MaxDragAngle"].map(|name| read.number(name, 0.0));
            if high > low {
                let local = frame.vector_to_object(axis);
                let begun = twist(&frame.inverse().times(&self.motion.base()), local);
                let all = begun + self.motion.turned;
                let over = all.clamp(low.to_radians(), high.to_radians()) - all;
                let back = CFrame::from_axis_angle(axis, f64::from(over));
                wanted = turned_about(&wanted, wanted.position, &back);
            }
        }
        let seen = frame.inverse().times(&wanted);
        match way {
            Way::Turn(_) | Way::Ball { .. } => seen,
            _ => self.kept_near(model, seen),
        }
    }

    fn kept_near(&self, model: &DataModel, seen: CFrame) -> CFrame {
        let read = model.read(self.start.detector);
        let limit = |name| read.vector(name).unwrap_or_default();
        let (low, high) = (limit("MinDragTranslation"), limit("MaxDragTranslation"));
        seen.with_position([0, 1, 2].map(|i| {
            let at = seen.position[i];
            if high[i] > low[i] {
                at.clamp(low[i], high[i])
            } else {
                at
            }
        }))
    }

    /// Whether what is dragged goes straight where it is to be: a script's own response
    /// moves nothing, and a physical one pushes what is loose.
    fn moves_at_once(&self, model: &DataModel) -> bool {
        match model.read(self.start.detector).item("ResponseStyle", 1) {
            0 => true,
            1 => self.pushed(model).is_none(),
            _ => false,
        }
    }

    /// The world and the mass of what a physical response pushes, if it is loose.
    fn pushed(&self, model: &DataModel) -> Option<(Rc<dyn PartWorld>, f32, InstanceId)> {
        let world = stage(model).world.borrow().clone()?;
        let view = world.assembly(model, self.start.part)?;
        let loose = view.mass.is_finite() && !world.is_grounded(model, self.start.part);
        loose.then_some((world, view.mass, view.root))
    }

    /// Pushes what a physical response moves towards where it is to be, for one step.
    pub fn push(&self, model: &mut DataModel, dt: f32) {
        let read = model.read(self.start.detector);
        if read.item("ResponseStyle", 1) != 1 || dt <= 0.0 {
            return;
        }
        let (Some(target), Some((world, mass, root))) = (self.target, self.pushed(model)) else {
            return;
        };
        let gain = read.number("Responsiveness", 10.0).clamp(0.0, 1.0 / dt);
        let most = read.number("MaxForce", 1e7).max(0.0) * dt;
        let most_turn = read.number("MaxTorque", 1e4).max(0.0) * dt;
        let by_middle = read.flag("ApplyAtCenterOfMass", false);
        let part = self.start.part;
        let Some(at) = model.read(part).cframe("CFrame") else {
            return;
        };
        let to = target.times(&model::pivot(model, self.object).inverse());

        let middle = world.assembly(model, part).map(|view| view.center);
        let held = at.point_to_world(self.held);
        let point = middle.filter(|_| by_middle).unwrap_or(held);
        let speed = world.velocity_at(model, part, point);
        let towards = scale(sub(to.point_to_world(point), point), gain);
        let fall = [0.0, model_gravity(model) * dt, 0.0];
        let missing = add(sub(towards, speed), fall);
        // How much a push there moves the point, beside what it moves the middle.
        let ease = middle.filter(|_| !by_middle).map_or(0.0, |middle| {
            let size = length(missing);
            if size < 1e-6 {
                return 0.0;
            }
            let along = scale(missing, 1.0 / size);
            let arm = sub(point, middle);
            let spun = world.torque(model, part, cross(arm, along), true);
            let eased = spun.map_or(0.0, |spun| dot(cross(spun, arm), along).max(0.0));
            // As much of it as the torque is too weak to hold it against.
            let turning = length(cross(arm, along)) * size * mass;
            let held = if turning > most_turn {
                most_turn / turning
            } else {
                1.0
            };
            eased * (1.0 - held)
        });
        let push = limited(scale(missing, 1.0 / (1.0 / mass + ease)), most);
        let impulse = if by_middle {
            Impulse::Middle(push)
        } else {
            Impulse::At(push, point)
        };
        world.push(model, part, impulse);

        // Then what turns it, which also takes back what the push at the point turned.
        let (axis, angle) = to.with_position([0.0; 3]).to_axis_angle();
        let spin = model.read(root).vector("AssemblyAngularVelocity");
        let wanted = scale(axis, angle as f32 * gain);
        let faster = sub(wanted, spin.unwrap_or_default());
        if let Some(torque) = world.torque(model, part, scale(faster, 1.0 / dt), false) {
            let turn = limited(scale(torque, dt), most_turn);
            world.push(model, part, Impulse::Turn(turn));
        }
    }
}

fn model_gravity(model: &DataModel) -> f32 {
    let workspace = model.service("Workspace");
    workspace.map_or(196.2, |workspace| {
        model.read(workspace).number("Gravity", 196.2)
    })
}

fn limited(push: [f32; 3], most: f32) -> [f32; 3] {
    let size = length(push);
    if size > most {
        scale(push, most / size)
    } else {
        push
    }
}

/// Puts a part or a model somewhere, and with a part all that is welded to it.
fn place(model: &mut DataModel, world: Option<&dyn PartWorld>, object: InstanceId, target: CFrame) {
    if !model.read(object).is("BasePart") {
        let _ = model::pivot_to(model, object, target);
        return;
    }
    let read = model.read(object);
    let offset = read.cframe("PivotOffset").unwrap_or(CFrame::IDENTITY);
    let to = target.times(&offset.inverse());
    let others = world.map(|world| world.moved_along(model, object, &to));
    let _ = model.set(object, "CFrame", Value::CFrame(to));
    for (part, at) in others.unwrap_or_default() {
        let _ = model.set_quietly(part, "CFrame", Value::CFrame(at));
    }
}
