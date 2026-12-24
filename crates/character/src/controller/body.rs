//! The body a character has in the physics world: an upright capsule on its feet, a box
//! that turns freely when it is loose, and none while it sits in a seat.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::part::PartShape;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};
use placewright_physics::{BodyId, BoxDesc, CapsuleDesc, Motion, PhysicsWorld, Surface};

/// How far the capsule reaches above the root part, in studs: room for a head.
pub const HEAD_ROOM: f32 = 1.0;

/// How high the root part of a character that sits on the ground is held, in studs.
const SITTING_HEIGHT: f32 = 0.5;

/// How long a character takes to stand up from lying, in seconds.
pub const RISE_SECONDS: f32 = 0.4;

/// The capsule of a character, from its root part and its hip height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub(super) radius: f32,
    pub(super) height: f32,
    /// How far the underside of the capsule is held above the floor.
    pub(super) float: f32,
    /// The centre of the root part, measured up from the centre of the capsule.
    pub(super) root_offset: f32,
    /// How thick the box of a loose character is: the root part's depth.
    depth: f32,
}

impl Shape {
    /// The box a sitting character's mass fills.
    pub(super) fn sitting_size(&self) -> [f32; 3] {
        [self.radius * 2.0, self.height, self.depth]
    }
}

/// What a character's body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    /// The capsule, which the controller holds upright.
    Upright,
    /// A box about the whole figure that turns and falls as any part does.
    Loose,
    /// A box about the head and the trunk that turns freely, for the forces of a
    /// `ControllerManager` to hold up and move.
    Driven,
    /// None: it is where its seat has it.
    Seated,
}

/// A character on its way up from lying.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rise {
    /// Where its root part lay.
    pub(super) from: CFrame,
    pub(super) seconds: f32,
}

/// What the controller keeps of one character between steps.
#[derive(Debug)]
pub(super) struct Body {
    /// The `Model`, or whatever holds the `Humanoid`.
    pub(super) character: InstanceId,
    pub(super) root: InstanceId,
    pub(super) shape: Shape,
    pub(super) form: Form,
    /// The turn about the vertical, in radians. Zero looks along -Z.
    pub(super) yaw: f32,
    /// How far the body leans over the way it faces, in radians: zero upright, a
    /// quarter turn face down along the water. Only swimming leans it.
    pub(super) tilt: f32,
    pub(super) state: HumanoidState,
    /// How long it has been in the state, in seconds.
    pub(super) since: f32,
    /// The `CFrame` last written to the root part. Any other value is a script's.
    pub(super) written: Option<CFrame>,
    /// The velocity and the spin last written there, likewise.
    pub(super) written_velocity: [f32; 3],
    pub(super) written_spin: [f32; 3],
    /// The speed its state's signal last reported.
    pub(super) reported_speed: f32,
    /// Whether the body's gravity is off, as it is while the height is held.
    pub(super) weightless: bool,
    pub(super) rise: Option<Rise>,
    /// The way it was asked to go in this step, in world space.
    pub(super) way: [f32; 3],
    /// Whether a script has just given it a velocity upwards, which no floor holds.
    pub(super) launched: bool,
    /// How fast what it stood on in the last step went up.
    pub(super) floor_rise: f32,
    /// How much longer it may not take hold of a ladder, in seconds.
    pub(super) no_climb: f32,
    /// The weld of the seat it has got up from, for as long as that is still there: the
    /// side that decides the tree has not yet heard.
    pub(super) left_seat: Option<InstanceId>,
    /// The states entered since they were last taken.
    pub(super) entered: Vec<HumanoidState>,
}

impl Body {
    /// Whether nothing holds the body upright, and it turns as any part does.
    pub(super) fn turns_freely(&self) -> bool {
        matches!(self.form, Form::Loose | Form::Driven)
    }

    /// The size of the box of a character that turns freely: from its soles to the top
    /// of its head if it is loose, and else from the underside of its root part.
    fn box_size(&self) -> [f32; 3] {
        let shape = &self.shape;
        let [wide, high, deep] = shape.sitting_size();
        let legs = if self.form == Form::Loose {
            shape.float
        } else {
            0.0
        };
        [wide, high + legs, deep]
    }

    /// The centre of that box as the root part sees it.
    fn box_offset(&self) -> CFrame {
        let legs = self.box_size()[1] - self.shape.height;
        CFrame::from_position([0.0, -self.shape.root_offset - legs / 2.0, 0.0])
    }

    /// Where the body's own centre is for a root part there.
    pub(super) fn centre(&self, root: &CFrame) -> CFrame {
        match self.form {
            Form::Loose | Form::Driven => root.times(&self.box_offset()),
            _ => {
                let [x, y, z] = root.position;
                CFrame::from_position([x, y - self.shape.root_offset, z])
            }
        }
    }

    /// Puts the body in the world, or another in place of the one there.
    pub(super) fn place<W: PhysicsWorld>(&mut self, world: &mut W, root: &CFrame) {
        let id = BodyId::Instance(self.root);
        world.remove(id);
        self.weightless = false;
        let at = self.centre(root);
        match self.form {
            Form::Upright => {
                let shape = &self.shape;
                let mut desc = CapsuleDesc::new(at.position, shape.radius, shape.height);
                // No friction: the controller alone decides how it moves over the floor
                // and along walls.
                desc.surface = Surface {
                    friction: 0.0,
                    elasticity: 0.0,
                    ..Surface::PLASTIC
                };
                world.set_capsule(id, &desc);
            }
            Form::Loose | Form::Driven => world.set_box(
                id,
                &BoxDesc {
                    cframe: at,
                    size: self.box_size(),
                    shape: PartShape::Block,
                    motion: Motion::Dynamic,
                    collides: true,
                    surface: Surface::PLASTIC,
                    hulls: None,
                    bulk: None,
                    // The physics sync puts it in that of the root part.
                    group: None,
                },
            ),
            Form::Seated => {}
        }
    }

    /// Gives the body another form where the root part is, moving as it was.
    pub(super) fn reform<W: PhysicsWorld>(&mut self, world: &mut W, form: Form, root: &CFrame) {
        if self.form == form {
            return;
        }
        let id = BodyId::Instance(self.root);
        let velocity = world.linear_velocity(id).unwrap_or(self.written_velocity);
        self.form = form;
        self.place(world, root);
        world.set_linear_velocity(id, velocity);
    }

    /// Where the root part is for where the body is.
    pub(super) fn root_at(&self, body: &CFrame) -> CFrame {
        if self.turns_freely() {
            return body.times(&self.box_offset().inverse());
        }
        let [x, y, z] = body.position;
        let upright = leaning([x, y + self.shape.root_offset, z], self.yaw, self.tilt);
        match &self.rise {
            Some(rise) => {
                let share = (rise.seconds / RISE_SECONDS).clamp(0.0, 1.0);
                let eased = share * share * (3.0 - 2.0 * share);
                rise.from.lerp(&upright, f64::from(eased))
            }
            None => upright,
        }
    }
}

/// The capsule of a character with that root part and `Humanoid`.
pub(super) fn shape_of(
    model: &DataModel,
    character: InstanceId,
    hum: InstanceId,
    root: InstanceId,
) -> Shape {
    let size = model
        .read(root)
        .finite_vector("Size")
        .unwrap_or(crate::build::ROOT_PART_SIZE);
    let radius = (size[0] / 2.0).max(0.1);
    let height = (size[1] + HEAD_ROOM).max(radius * 2.0);
    let mut float = humanoid::standing_height(model, character, hum);
    if humanoid::state(model, hum) == HumanoidState::Seated {
        float = float.min(SITTING_HEIGHT);
    }
    Shape {
        radius,
        height,
        float: float.max(0.0),
        // The undersides of the capsule and of the root part are level.
        root_offset: (size[1] - height) / 2.0,
        depth: size[2].max(0.1),
    }
}

/// The frame of a root part at `position` turned by `yaw` and leaning `tilt` over the
/// way it faces.
fn leaning(position: [f32; 3], yaw: f32, tilt: f32) -> CFrame {
    if tilt == 0.0 {
        return CFrame::upright(position, yaw);
    }
    let (sin, cos) = yaw.sin_cos();
    let (st, ct) = tilt.sin_cos();
    CFrame {
        position,
        rotation: [
            [cos, -sin * st, sin * ct],
            [0.0, ct, st],
            [-sin, -cos * st, cos * ct],
        ],
    }
}

/// The turn and the lean of a frame: what [`leaning`] made it from.
pub(super) fn turn_and_lean(cframe: &CFrame) -> Option<(f32, f32)> {
    let (look, up) = (cframe.look_vector(), cframe.up_vector());
    // Lying flat it looks straight down, and its top points the way it faces.
    let yaw = if up[1].abs() < 0.7 {
        yaw_towards(up[0], up[2])?
    } else {
        yaw_towards(look[0] * up[1], look[2] * up[1])?
    };
    let (sin, cos) = yaw.sin_cos();
    let ahead = -(up[0] * sin + up[2] * cos);
    Some((yaw, ahead.atan2(up[1])))
}

/// The turn that looks along a direction over the ground, if it has one.
pub(super) fn yaw_towards(x: f32, z: f32) -> Option<f32> {
    ((x * x + z * z).sqrt() > 1e-4).then(|| (-x).atan2(-z))
}

/// `from` moved towards `to` by at most `step`, the short way round.
pub(super) fn turn_towards(from: f32, to: f32, step: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let difference = (to - from + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
    if difference.abs() <= step {
        to
    } else {
        from + step.copysign(difference)
    }
}
