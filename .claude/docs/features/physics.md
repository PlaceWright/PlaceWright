# Physics

The detail of the Physics, Touch events and spatial queries, and Welds and constraints rows of the [feature list](index.md). How it is built is in [the physics design](../design/physics.md); how near it is to Studio is in [the physics places](../physics-places.md).

Each line is Built, Partial or Not built, as in the feature list.

## The world

| Feature | Status | Note |
|---|---|---|
| `Workspace.Gravity` | Built | |
| `Workspace.FallenPartsDestroyHeight` | Built | A loose part below it is destroyed; a character dies |
| Fixed step | Built | 240 Hz, as Studio's, four to each scheduler step |
| The same result on every machine | Built | One thread and software maths, in the browser too |
| Sleeping | Built | A part at rest is not simulated or written |
| Continuous collision for fast parts | Not built | A character's capsule has it; parts do not |
| `Workspace` physics settings | Not built | `PhysicsSteppingMethod`, `Retargeting` and the rest are not read |

## Part properties

| Property | Status | Note |
|---|---|---|
| `CFrame`, `Size` | Built | |
| `Anchored` | Built | Set from a script, it stops a part or lets it fall from rest |
| `CanCollide` | Built | A part that does not collide still falls |
| `Shape` | Built | See [shapes](#shapes) |
| `Material` | Built | Density, friction and elasticity by material, as `PhysicalProperties.new(material)` gives |
| `CustomPhysicalProperties` | Built | Density, friction, elasticity and both weights |
| `AssemblyLinearVelocity`, `AssemblyAngularVelocity` | Built | Read and set; `Velocity` and `RotVelocity` are views of them |
| A velocity on an anchored part | Not built | A conveyor or turntable carries nothing |
| `Massless` | Built | In an assembly whose root has mass |
| `CanTouch`, `CanQuery` | Not built | |
| `CollisionGroup` | Not built | |
| `RootPriority` | Built | |
| `AssemblyMass`, `AssemblyCenterOfMass`, `AssemblyRootPart`, `Mass`, `CenterOfMass` | Not built | The world knows a body's mass; scripts cannot read it |
| `MaterialVariant`'s physical properties | Not built | |

## Part methods

| Method | Status |
|---|---|
| `GetMass` | Not built |
| `ApplyImpulse`, `ApplyImpulseAtPosition`, `ApplyAngularImpulse` | Not built |
| `GetVelocityAtPosition` | Not built |
| `GetTouchingParts`, `GetConnectedParts`, `GetJoints`, `GetRootPart` | Not built |
| `CanCollideWith` | Not built |
| `SetNetworkOwner`, `GetNetworkOwner`, `SetNetworkOwnershipAuto`, `GetNetworkOwnershipAuto`, `CanSetNetworkOwnership` | Built |
| `Model:BreakJoints`, `Model:GetBoundingBox`, `Model:PivotTo`, `Model:MoveTo` | Not built |

## Shapes

| Shape | Status | Note |
|---|---|---|
| Block, ball, cylinder | Built | Mass as `GetMass` gives in Studio |
| `WedgePart`, `CornerWedgePart` | Built | |
| `TrussPart` | Partial | Collides as its box |
| `MeshPart`, a part with a `SpecialMesh` | Partial | Collides as its box; `CollisionFidelity` is not read |
| Unions and other solid modelling | Partial | Collides as its box |
| `Terrain` | Built | A mesh of its surface for each chunk, rebuilt only where the terrain changed; see [terrain](terrain.md#collision) |

## Behaviour against Studio

Held to Studio's record of the 32 [physics places](../physics-places.md#where-we-differ), which gives the share of parts that match in each.

| Behaviour | Status | Note |
|---|---|---|
| Dropping and resting | Built | |
| Friction and sliding, with weights | Built | A block can turn as it leaves a ramp where Studio's does not |
| Elasticity and bouncing, with weights | Built | The bounce is our own, above 20 studs a second |
| Stacks, piles, seesaws | Built | |
| Rolling | Partial | A round part never slows as it rolls; Studio's stops |
| Tumbling | Partial | A part dropped on a corner or an edge tumbles another way; a cylinder dropped from a height is not tipped onto an end |
| Collisions between moving parts | Partial | A round part comes back off a wall at another speed; dominoes fall at another pace |

## Joints and constraints

| Feature | Status | Note |
|---|---|---|
| `Motor6D` | Partial | Places its `Part1` for [animation](../design/rig-and-animation.md#joints); the joined part has no mass and no collision |
| Assemblies | Partial | Welded parts are one body. The properties and methods that name an assembly are not built |
| `Weld`, `ManualWeld`, `Snap`, `Glue`, `ManualGlue` | Built | `C0`, `C1`, `Enabled`, `Active` |
| `WeldConstraint` | Built | `Part0`, `Part1`, `Enabled`, `Active` |
| `RigidConstraint` | Built | |
| `Attachment` | Built | Its frame, axes and world properties, read and set; nested ones too |
| `Bone` | Partial | An attachment. `Transform` is held and read and moves no mesh |
| `HingeConstraint` | Built | Free, motor and servo, limits, `Restitution`, `CurrentAngle` |
| `BallSocketConstraint` | Built | Cone and twist limits, `Restitution`, `MaxFrictionTorque` |
| `PrismaticConstraint` | Built | Free, motor and servo, limits, `CurrentPosition` |
| `CylindricalConstraint` | Built | Both axes, `InclinationAngle`, `CurrentAngle`, `CurrentPosition` |
| `UniversalConstraint` | Built | The limit cone |
| `PlaneConstraint` | Built | |
| `RopeConstraint` | Built | `Restitution`, the winch, `CurrentDistance` |
| `RodConstraint` | Built | Both limit angles, `CurrentDistance` |
| `SpringConstraint` | Built | `MaxForce`, length limits, `CurrentLength` |
| `TorsionSpringConstraint` | Built | `MaxTorque`, the limit cone, `Restitution` |
| `AlignPosition`, `AlignOrientation` | Built | One and two attachments, each `ForceLimitMode`, `RigidityEnabled`, `ReactionForceEnabled` |
| `LinearVelocity`, `AngularVelocity` | Built | Vector, line and plane; each `RelativeTo` |
| `VectorForce`, `Torque`, `LineForce` | Built | |
| `AnimationConstraint` | Built | Kinematic, and by force |
| `NoCollisionConstraint` | Built | |
| `Visible` on a constraint or attachment | Partial | Drawn in [a look of our own](../design/constraints.md#what-is-drawn); movers, `PlaneConstraint` and `RigidConstraint` are not |
| `BodyVelocity`, `BodyPosition`, `BodyGyro`, `BodyForce` and the other older movers | Not built | |
| `Motor`, `Rotate`, `RotateP`, `RotateV` | Not built | |
| `Explosion` | Partial | Throws parts, breaks joints and fires `Hit`; leaves no crater. See [effects](effects.md#explosion) |

## Queries and events

| Feature | Status | Note |
|---|---|---|
| `Workspace:Raycast` | Partial | Gives `Instance`, `Position`, `Normal`, `Distance` and `Material`. `RaycastParams` and the result are plain tables, and only `FilterDescendantsInstances` and `FilterType` are read |
| `Blockcast`, `Spherecast`, `Shapecast` | Not built | |
| `GetPartsInPart`, `GetPartBoundsInBox`, `GetPartBoundsInRadius`, `OverlapParams` | Not built | |
| `Touched`, `TouchEnded` | Not built | |
| `PhysicsService` collision groups | Not built | |

## Characters and the network

| Feature | Status | Note |
|---|---|---|
| A character against the world | Partial | One capsule; see [the character](../design/character.md). Its rig's parts collide with nothing |
| A character pushing loose parts | Partial | Pushed only along the way it walks, and only the first part met; one another side simulates moves after the time the word takes to cross |
| A character carried by a moving floor | Not built | |
| Network ownership of loose parts | Built | See [replication](replication.md#network-ownership) |
