# Constraints

Part of the [headless core design](../core-design.md): attachments, welds, joints, springs, ropes and movers, from what the tree holds to what moves and what is drawn.

What each constraint should do in numbers is in [the constraints place](../constraints-place.md); what is built of each class is in [the physics list](../features/physics.md#joints-and-constraints).

## Attachments

`placewright_core::constraint` answers what follows from other properties, for the physics, the scripts and the scene alike: an attachment's `WorldCFrame`, `WorldPosition`, `WorldOrientation`, `WorldAxis` and `WorldSecondaryAxis`, and a constraint's `CurrentAngle`, `CurrentPosition`, `CurrentDistance`, `CurrentLength` and `Active`. They are worked out at each read and never stored. Setting one of an attachment's world properties sets its `CFrame`.

An attachment may be inside another, and one in the `Terrain` is fixed to the world. A `Bone` is an attachment here.

## Welded parts

`crates/physics/src/assembly.rs` groups the parts that `Weld`, `Snap`, `ManualWeld`, `Glue`, `ManualGlue`, `WeldConstraint`, `RigidConstraint`, `Motor`, `Motor6D` and a kinematic `AnimationConstraint` join. A group is one Rapier body with a collider for each part (`PhysicsWorld::set_assembly`), so nothing can pull it apart.

- The root is an anchored part if there is one, else a part with mass before a `Massless` one, then the highest `RootPriority`, then a `Seat` or `VehicleSeat`, then the largest.
- Parts that join share their motion by their masses; one that leaves goes on as it was going.
- A `WeldConstraint` holds its parts as they stood when it took hold. The other welds put the second part where their offsets say.
- **Proposed:** two anchored parts are never of one group. What is welded to both goes with the nearer.
- Setting the `CFrame` of any part of a group moves the whole group; setting its `Position` moves it alone.
- A part welded to a character's limb goes where the limb goes, whether it is parented in the character, in an `Accessory` or `Tool` there, or elsewhere. It collides with nothing and is placed after the limbs are, once in each scheduler step. Every side places its own copy.
- The side that simulates writes where a `WeldConstraint` holds its parts to the weld's `CFrame0`, the property place files keep it in, and from then on every side goes by that: a client's character is never quite where the server had it when the weld took hold, and [scaling a model](instance-tree.md#pivots-and-scale) changes it. A weld takes hold anew, and is written again, when one of its parts is moved alone. The side that simulates does not read a stored `CFrame0` before the weld first takes hold there.

## A step of a constraint

`Constraints::sync` finds the enabled constraints whose attachments are on parts, and `Constraints::solve` runs before each of the four parts of a step. It works out from where the attachments are now:

- **Joints**, with each of the six axes free, locked, limited, driven at a speed with a most force, or sprung. The world's own `JointDesc` names no engine type.
- **Forces**, for springs, `LineForce`, `VectorForce`, `Torque` and sprung movers. The force is taken from where the bodies will be 0.375 of the way through the step, so that a spring or an orbit neither gains nor loses.

The world settles a joint's axes one after another, so a driven axis falls a little short by the same amount at each step. `Trim` in `rows.rs` measures the shortfall and asks for that much more.

A limit throws its axis back at `Restitution` times the speed it was met at, if that is above 0.1.

A servo goes at `AngularSpeed` or `Speed`, and near its target at half its `Responsiveness` times what is left. `AlignPosition` and `AlignOrientation` are drawn like a spring that comes to rest soonest without passing its goal, of half the `Responsiveness` in radians a second. Both are fitted to Studio's record of [station 32](../physics-places.md).

A constraint at rest does not keep its parts awake. Changing one, or moving an attachment on an anchored part, wakes them.

Constraints run where the parts they join are simulated, which is the server; a client shows its parts where the server puts them. One on a character's part holds the character's capsule.

## Ropes, rods and ball sockets in series

The engine settles joints one by one, a few times in each step, so the first link of a long chain never feels the weight at the end, and a rope of twenty links came apart. `crates/physics/src/constraint/chains.rs` solves them together. Each taut rope is one unknown, each rod one, and each ball socket three; those that share moving bodies are one set of linear equations, solved directly. It does this three times in each part of a step:

1. Before it, the pulls after which no ends will be parting. They go to the engine as forces.
2. After it, the shifts that close what gap is left, without adding speed.
3. After that, the blows that leave no ends parting.

A slack rope takes no part: one whose pull would push is left out, and taken up again if its ends part. The engine's own limit on a rope stands half a stud further out, for what is left here: a chain whose equations take more than 262,144 numbers is left to the engine. So is a chain of hinges.

A contact that loads a rope in the middle of a step is felt only by the second and third.

## What is drawn

`crates/scene/src/parts/constraints.rs`, and `crates/scene/src/adorn/movers.rs` for the last six rows, add plain blocks to the scene for each attachment and enabled constraint whose `Visible` is on. The renderer knows nothing of them. **Proposed:** the looks are ours.

| Class | Drawn as |
|---|---|
| `Attachment`, `Bone` | A small green ball |
| `RopeConstraint` | A line of round bars, hanging by its slack |
| `RodConstraint` | A round bar |
| `SpringConstraint` | A coil of `Coils`, `Radius` and `Thickness`, 32 turns at most |
| `TorsionSpringConstraint` | A flat coil about its axis |
| `BallSocketConstraint`, `UniversalConstraint` | A ball |
| `HingeConstraint` | A short round bar along its axis |
| `PrismaticConstraint`, `CylindricalConstraint` | A bar between the attachments and a block at the second; a cylinder's rotation axis if `RotationAxisVisible` |
| `VectorForce`, `LinearVelocity` | An arrow 2.5 studs long from the first attachment the way it pushes, however strongly, by `RelativeTo`. A `LinearVelocity` in `Plane` mode has a square in its plane too |
| `Torque`, `AngularVelocity` | An arrow along the axis, with another bent three quarters of the way round it the way it turns, as the public page's picture shows |
| `AlignPosition` | An arrow from the first attachment to where it is to go |
| `AlignOrientation` | The turning arrow about the first attachment's axis, and a straight one the way that axis is to point |
| `LineForce` | A bar between the attachments, with a head on the first half the way the first is pushed, and one on the other half if `ReactionForceEnabled` |
| `PlaneConstraint`; `RigidConstraint` | A square of 3 studs across the first attachment's axis, with a short arrow along it; a bar between the attachments |

What pushes or turns with no strength has no way to point, and draws nothing.

## Cost

In a release build, on the development machine, for one scheduler step of four parts:

| Scene | A step |
|---|---|
| The constraints place, everything moving | 2.4 ms |
| 500 hinged bars, all swinging | 3.2 ms |
| A rope of 200 links hung by one end | 2.9 ms |

`cargo test -p placewright-physics --release --test all constraints_place:: -- --ignored --nocapture` prints them. Reading properties from the tree would cost more than all the rest, so a part's and a constraint's are read again only when `DataModel::settings_revision` says one of them changed; where a part is and how it moves do not count.

## Tests

- `crates/physics/tests/all/constraints_place.rs`: each station of the constraints place against its number, and the measurement above.
- `crates/physics/tests/all/studio_record.rs`: stations 30 and 32 against Studio's record.
- `crates/script/tests/all/constraints.rs`: what scripts read and set.
- `crates/scene/tests/all/constraints.rs`: what is drawn.
- `crates/player/src/tests/parts.rs`: the server's motion reaching a client, and a part welded to a hand.
