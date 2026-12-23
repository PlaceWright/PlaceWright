# The constraints place

`fixtures/places/08-constraints/Constraints.rbxlx` is the Baseplate, widened to 400 by 400 studs, with 30 stations in `Workspace.Stations`, one or more for each constraint. `placewright.toml` beside it names the place. There is no record of what Studio does with it: the numbers below are worked out from each station's sizes, masses and gravity of 196.2.

A station is a folder named `<number> <title>`, on a dark pad 42 studs square, with its title on a sign over it. The stations stand 48 studs apart in rows of six, the first row nearest the spawn, and each works by itself. `ServerScriptService.Driver` turns targets, switches and forces over; everything in it follows one clock from the start of the server, so what a station should be doing at any time can be said.

`crates/physics/tests/constraints_place.rs` plays the place with no player and no script and holds each station to its number; it does itself what the script would.

## The stations

| Station | Holds | What it should do |
|---|---|---|
| 01 Attachment | `Bar` on a hinge motor, `Tip` on it and `Nested` in `Tip`; `Follower` | The bar turns at 1 rad/s. The script puts `Follower` at `Nested.WorldPosition` each frame, 6.6 studs from the post's axis |
| 02 BallSocketConstraint | `ConeArm`, `TwistBar`, `StiffArm`, `LooseArm` | The arm falls to 30 degrees from upright and no further. The bar, spun at 3 rad/s, stays within 60 degrees of twist. The stiff arm's friction torque, 3000, is above its weight's 2.8 g × 2.75 = 1511, so it stays level; the loose arm falls and swings |
| 03 Ball socket chain | `Link1` to `Link10` and `Weight`; `Bead1` to `Bead10` | The chain swings from 30 degrees with no joint coming apart by more than a tenth of a stud. The beads hang between two posts and are still after 20 s |
| 04 HingeConstraint: pendulum | `Bar`, 10 long, hung by its end from 10 degrees | Period 1.16 s: 2π √(33.4 / (5 g)) |
| 05 HingeConstraint: limits | `Door`, turning at 4 rad/s, limits ±80, `Restitution` 0.5 | Reaches the first limit after 0.35 s, comes back at 2 rad/s, then at 1 |
| 06 HingeConstraint: motor | `SteadyWheel`, `SlowWheel` | 3 rad/s at once; 6 rad/s after 3 s, by `MotorMaxAcceleration` 2 |
| 07 HingeConstraint: servo | `Arm` | Steps between 0, 60, 0 and -60 degrees every 2 s at 2 rad/s, there in about 0.6 s |
| 08 PrismaticConstraint | `Slider` on a rail 20 degrees down, `Shuttle`, `Platform` | Slides 16 studs in 0.69 s, and bounces 4 studs back up. Goes to and fro at 6 studs/s. Goes between 2 and 8 studs at 4 studs/s |
| 09 CylindricalConstraint | `Rotor`, `Wheel` | Climbs between 4 and 11 studs at 3 studs/s while it turns at 4 rad/s. Slides at 2 studs/s while it turns at 3 rad/s about an axis 90 degrees from its slide |
| 10 SpringConstraint | Three weights of 44.8 on springs of 2000 | Rest 10.4 studs long: 6 + 44.8 g / 2000. `FreeWeight` bobs every 0.94 s and keeps on, `DampedWeight` settles, `LimitedWeight` hangs at its `MaxLength`, 9 |
| 11 RopeConstraint | `SwingBall`, `DropBall` | Period 1.56 s: 2π √(12 / g). The other falls until its rope of 12 is taut |
| 12 Rope bridge | Ten planks, 22 ropes of 0.6 studs | Hangs 4.8 studs down in its middle, with no rope longer than its length. A character can stand on it and does not weigh it down |
| 13 RopeConstraint: winch | `Load` | Goes between 14 and 4 studs under the crane at 4 studs/s, in 2.5 s |
| 14 RodConstraint | `SwingBall`, `LeanBall` | Period 1.42 s: 2π √(10 / g). The rod under the other leans 25 degrees at most, `LimitAngle0` |
| 15 WeldConstraint | `Rod`, `Bob`, `EarLeft`, `EarRight`; `Held` | The four swing as one body with a period of 1.35 s. The script lets `Held` go at 4 s and takes it back at 7 s |
| 16 RigidConstraint | `Arm` on a hinge motor; `Board` | The board, saved apart from the arm, is held under its end as it turns at 0.8 rad/s |
| 17 NoCollisionConstraint | `Shelf`, `Lands`, `Passes` | One block rests on the shelf, the other falls through it to the ground |
| 18 UniversalConstraint | `Input`, `Output` | Driven at 2 rad/s, the output, 30 degrees off its line, turns between 1.73 and 2.31 rad/s, and as far as the input over a turn |
| 19 PlaneConstraint | `Puck`, tied to its post by a rope of 6 | Circles every 3.14 s and stays level at 5 studs |
| 20 TorsionSpringConstraint | `FreeDoor`, `DampedDoor`, let go at 60 degrees | Period 3.09 s: 2π √(242 / 1000). One keeps on, the other settles at 0 |
| 21 LineForce | `One` and `Two`; `Lifted` | Two balls 12 studs apart pull each other by the inverse square of their distance and circle every 4 s. A force of twice its weight lifts the block to the magnet for 2 s, then lets it fall for 2 |
| 22 VectorForce | `Hover`, `LeanBall`, `Pinwheel` | A force equal to its weight, in the world's frame, holds the block still. One of tan 20° of its weight, in the turning pointer's frame, leans the ball 20 degrees that way. One in the pinwheel's own frame, 4 studs out, speeds it up at 2 rad/s² |
| 23 Torque | `Wheel` | Speeds up at 2 rad/s², to 4 rad/s in 2 s, then as the script turns the torque round, back through 0 to -4 |
| 24 AlignPosition | `Mover`, `Chaser`, `Weak`, `PerAxis`, `Rigid` | The mover goes between two places 16 studs apart, with (1 + 5t) e^(-5t) of the way left after t seconds, by `Responsiveness` 10; the chaser keeps 6 studs over it. The weak one, given half its weight, stays on the ground. The per-axis one slides across and does not rise. The rigid one stays where its two attachments meet |
| 25 AlignOrientation | `Turner`, `Copy`, `Arrow` | Turns to three poses, one every 2 s. The copy takes the turner's pose. The arrow's X axis points at the moon |
| 26 LinearVelocity | `Vector`, `Line`, `Plane` | 6 studs/s to and fro. 5 studs/s to and fro along the line, and otherwise free. 4 studs/s round a square in an upright plane, held against its weight |
| 27 AngularVelocity | `Top`; `Lower` and `Upper` | Turns at 4 rad/s. The two turn at 2 and -2 rad/s, 4 apart, by the reaction |
| 28 AnimationConstraint | `KinematicArm`, `ForcedArm` | Both swing 50 degrees each way every 3.14 s as the script sets `Transform` |
| 29 Suspended car | `Chassis`, `Cab`, four wheels on cylindrical motors and springs | Runs at 6 studs/s, 4 rad/s on wheels of 1.5, and turns back every 3 s. It leans 5 degrees, as the cab sits behind its middle |
| 30 To push | A turnstile, a punch bag, a seesaw, sprung doors, a cart on a rail | At rest until a character walks into them |

## Every class

| Class | State | Station |
|---|---|---|
| `Attachment` | Built | 01, and every other |
| `Bone` | Partial: an attachment; its `Transform` moves no mesh | None |
| `AlignOrientation` | Built | 25 |
| `AlignPosition` | Built | 24 |
| `AngularVelocity` | Built | 27 |
| `AnimationConstraint` | Built | 28 |
| `BallSocketConstraint` | Built | 02, 03 |
| `CylindricalConstraint` | Built | 09, 29 |
| `HingeConstraint` | Built | 04 to 07 |
| `LineForce` | Built | 21 |
| `LinearVelocity` | Built | 26 |
| `NoCollisionConstraint` | Built | 17 |
| `PlaneConstraint` | Built | 19 |
| `PrismaticConstraint` | Built | 08 |
| `RigidConstraint` | Built | 16 |
| `RodConstraint` | Built | 14 |
| `RopeConstraint` | Built | 11, 12, 13 |
| `SpringConstraint` | Built | 10 |
| `Torque` | Built | 23 |
| `TorsionSpringConstraint` | Built | 20 |
| `UniversalConstraint` | Built | 18 |
| `VectorForce` | Built | 22 |
| `WeldConstraint` | Built | 15 |

[Constraints](design/constraints.md) says how they work, and [the physics list](features/physics.md#joints-and-constraints) what is missing of each. The older body movers are not built: `BodyAngularVelocity`, `BodyForce`, `BodyGyro`, `BodyPosition`, `BodyThrust`, `BodyVelocity` and `RocketPropulsion`.
