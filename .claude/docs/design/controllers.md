# Controllers and sensors

Part of the [headless core design](../core-design.md): what moves an assembly by a `ControllerManager`, what its sensors find, and the hinges a `VehicleSeat` turns. What is built is listed in [characters](../features/characters.md#controllers).

| File | Holds |
|---|---|
| `crates/core/src/classes/sensor.rs` | What a sensor finds, kept beside the instance and not in the tree |
| `crates/physics/src/sensors.rs`, `ladder.rs` | Looking: floors, ladders, water, air |
| `crates/physics/src/controllers.rs` | `ControllerManager` and its four controllers |
| `crates/physics/src/vehicles.rs` | The hinges of a `VehicleSeat` |
| `crates/script/src/characters/sensors.rs` | The script API |

## Who moves what

Once a step, after the world is in step with the tree, `read_controllers` reads each `ControllerManager` in `Workspace` with a `RootPart` whose body moves on this side; before each of the 4 steps, `drive` adds the forces its active controller asks for. A place with no manager has nothing to read. A character driven so crosses the wire as any other does, by where its root part is.

- `Active` says whether the controller works. A `GroundController` works only over a floor its `GroundSensor` finds, and is tried again each step. One whose root part is anchored stays active and pushes nothing.
- While the character's `Humanoid` has `EvaluateStateMachine` on, or is dead, the manager does nothing. **Proposed.**
- With it off and a manager there, the character's body is a box about its head and trunk that turns freely. The `Humanoid` looks for no floor, changes no state and no collisions, and applies no forces. A state a script sets fires its events on that side and is not told to the other. `MoveDirection` and the speeds of `Running`, `Swimming` and `Climbing` are still told.
- A server lets such a character go as fast as `BaseMoveSpeed` times the largest `MoveSpeedFactor` allows, if that is more than `WalkSpeed`.

## The controllers

The pages give the parts and not the sums, so the laws are **Proposed**:

- **Ground.** The underside of the root part is held `GroundOffset` over the floor, never pulled down to it. Speed changes over `AccelerationTime` or `DecelerationTime`, by no more than friction allows: the controller's and the floor's, mixed by their weights. A floor that moves carries it, and a loose one is pushed back.
- **Air.** Steers across `UpDirection` with at most `MoveMaxForce`. With no way to go it keeps its speed, or stops if `MaintainLinearMomentum` is off.
- **Climb.** `MovingDirection` ahead of the part is up the surface, and to its side is along it. It holds the part's front half a stud off, against gravity too, with at most `MoveMaxForce`. With nothing sensed it does nothing.
- **Swim.** Goes every way, without weight. The body lies with its top towards `FacingDirection` and its front down.
- **Turning.** The speed and the torque each controller names are the most it uses, and it slows in time to stop where it is to face. `BalanceRigidityEnabled` takes the limits off keeping upright.

## Sensors

An `OnRead` sensor looks when a script or a manager reads it, and fires `OnSensorOutputChanged` if it finds something else than last time. A `Manual` one keeps what it last found until a script writes it. None sees its own assembly, the rest of its character, or parts that do not collide. **Proposed:**

- `SearchDistance` of a floor is measured from the underside of the part, and of a ladder from its front. A ball as wide as the part is sent down, so that it stands on an edge. `MaxSlopeAngle` of the character's `Humanoid` holds, or else 89 degrees.
- A ladder is what a [climbing](character.md#climbing) character takes for one. The two `Classic` modes look as the others do.
- A `BuoyancySensor` tests nine columns of its part's box against the water.
- `FluidForceSensor` adds up what [the air](physics.md#air) did to the assembly in the last step; `EvaluateAsync` works it out for the part alone.

## Vehicles

A `VehicleSeat` finds each `Rotate`, `RotateP` and `RotateV` joint between what it is rigidly joined to and something else. While someone sits in it, or its pedals are set, and it is not `Disabled`, it turns those whose axle lies across it. **Proposed:** a wheel turns as fast as makes it roll at `MaxSpeed`, gains `Torque` studs a second each second, and `TurnSpeed` is the turn in radians a second the wheels of the two sides are set apart for. A `HingeConstraint` is left to scripts.
