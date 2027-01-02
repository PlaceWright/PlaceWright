# Physics

The detail of the Physics, Touch events and spatial queries, and Welds and constraints rows of the [feature list](index.md). How it is built is in [the physics design](../design/physics.md); how near it is to Studio is in [the physics places](../physics-places.md).

Each line is Built, Partial or Not built, as in the feature list, or Platform only for what needs Roblox itself.

## The world

| Feature | Status | Note |
|---|---|---|
| `Workspace.Gravity` | Built | |
| `Workspace.FallenPartsDestroyHeight`, `FallHeightEnabled` | Built | A loose part below it is destroyed, with each model that leaves empty; a character dies. On a client, its own scripts' parts alone |
| Fixed step | Built | 240 Hz, as Studio's, four to each scheduler step |
| The same result on every machine | Built | One thread and software maths, in the browser too |
| Sleeping | Built | A part at rest is not simulated or written |
| Fast parts | Built | As in Studio, one can pass through a thin wall. It is told of what it passed: see [touches](#touches) |
| `Workspace:GetNumAwakeParts`, `GetRealPhysicsFPS`, `GetPhysicsThrottling`, `PGSIsEnabled`, `DistributedGameTime` | Built | Nothing is ever slowed, so the rate is always 60 and the throttling 100 |
| `Workspace.PhysicsSteppingMethod`, `NextGenerationPhysicsSolver`, `UseFixedSimulation` | Platform only | Every part is stepped at 240 Hz, whichever is asked for |
| `Workspace.FluidForces`, `AirDensity`, `AirTurbulenceIntensity`, and `GlobalWind` on parts | Built | Off unless the place file turns `FluidForces` on, as on Roblox, which gives scripts no way to. [The law is ours](../design/physics.md#air) |
| `WorldRoot:StepPhysics`, `IKMoveTo`, `PhysicsSettings` | Platform only | For plugins and Studio: refused to a game's scripts |

## Part properties

| Property | Status | Note |
|---|---|---|
| `CFrame`, `Position`, `Orientation`, `Rotation`, `Size` | Built | By its `CFrame` a part takes its assembly along; by its `Position` or a turn it moves alone and a `WeldConstraint` holds it there |
| `Anchored` | Built | Set from a script, it stops a part or lets it fall from rest |
| `CanCollide` | Built | A part that does not collide still falls |
| `CanTouch`, `CanQuery` | Built | `CanQuery` counts only where `CanCollide` is off |
| `CollisionGroup`, `CollisionGroupId` | Built | See [collision groups](#collision-groups) |
| `Shape` | Built | See [shapes](#shapes) |
| `Material`, `MaterialVariant` | Built | Density, friction and elasticity by material, or the variant's own |
| `CustomPhysicalProperties` | Built | Density, friction, elasticity and both weights |
| `CurrentPhysicalProperties` | Built | |
| `Massless`, `RootPriority` | Built | |
| `Mass`, `CenterOfMass` | Built | A mesh's or a union's by [what it encloses](../design/physics.md#meshes) |
| `AssemblyMass`, `AssemblyCenterOfMass`, `AssemblyRootPart` | Built | |
| `AssemblyLinearVelocity`, `AssemblyAngularVelocity` | Built | The whole assembly's, from whichever part. On an anchored part they move its surface, as a conveyor or turntable |
| `ResizeIncrement`, `ResizeableFaces`, `ExtentsCFrame`, `ExtentsSize` | Built | |
| `Velocity`, `RotVelocity`, `SpecificGravity`, `Friction`, `Elasticity`, `brickColor`, `formFactor` | Built | Older names |
| `EnableFluidForces` | Built | |
| `MeshSize` | Built | As the place file states it |
| `FluidFidelity` | Built | Each choice blows on the hulls the part collides as |
| `ReceiveAge` | Platform only | Reads its default |

## Part methods

| Method | Status | Note |
|---|---|---|
| `GetMass`, `getMass` | Built | |
| `ApplyImpulse`, `ApplyImpulseAtPosition`, `ApplyAngularImpulse` | Built | Heeded on the side that simulates the part |
| `AngularAccelerationToTorque`, `TorqueToAngularAcceleration` | Built | |
| `GetVelocityAtPosition` | Built | |
| `GetTouchingParts` | Built | One that does not collide counts while its touches are listened to |
| `GetConnectedParts`, `GetJoints`, `GetNoCollisionConstraints`, `GetRootPart`, `IsGrounded` | Built | |
| `CanCollideWith` | Built | |
| `GetClosestPointOnSurface` | Built | |
| `BindToCollisionSummaries` | Built | Called after each step in which something was in contact |
| `Resize`, `resize`, `GetRenderCFrame` | Built | |
| `BreakJoints`, `breakJoints`, `MakeJoints`, `makeJoints`, on a part or a `Model` | Built | `MakeJoints` joins touching surfaces by their `SurfaceType` |
| `Workspace:JoinToOutsiders`, `UnjoinFromOutsiders`, `BreakJoints`, `MakeJoints` | Built | |
| `CanSetNetworkOwnership`, `SetNetworkOwner`, `GetNetworkOwner`, `SetNetworkOwnershipAuto`, `GetNetworkOwnershipAuto` | Built | See [replication](replication.md#network-ownership) |
| `UnionAsync`, `SubtractAsync`, `IntersectAsync` | Built | In [parts](parts.md#solid-modelling) |

## Shapes

| Shape | Status | Note |
|---|---|---|
| Block, ball, cylinder | Built | Mass as `GetMass` gives in Studio |
| `WedgePart`, `CornerWedgePart` | Built | Exact |
| `TrussPart` | Built | Collides as its box |
| `MeshPart` | Built | Collides by its `CollisionFidelity`: its box, its hull, or [cut into hulls](../design/physics.md#meshes), on the server and on each client. It is its box until its mesh has come |
| A part with a `SpecialMesh` | Built | Collides as the part, whatever it shows, as on Roblox |
| `UnionOperation` and other solid modelling | Built | Collides as its `CollisionFidelity` says, once it is [made a mesh](../design/meshes.md#unions), from the place or by a script; one that cannot be is its box |
| `Terrain` | Built | A mesh of its surface for each chunk, rebuilt only where the terrain changed; see [terrain](terrain.md#collision) |

## Behaviour against Studio

Held to Studio's record of the 32 [physics places](../physics-places.md#where-we-differ), which gives the share of parts that match in each.

| Behaviour | Status | Note |
|---|---|---|
| Dropping and resting | Built | |
| Friction and sliding, with weights | Built | A block can turn as it leaves a ramp where Studio's does not |
| Elasticity and bouncing, with weights | Built | The bounce is our own, above 3 studs a second |
| Stacks, piles, seesaws | Built | |
| Rolling | Built | A round part slows as Studio's does, by the turning it loses. Parts that must roll to a stop by friction alone are the furthest off, 63% of them matching |
| Tumbling | Built | A cylinder dropped from a height is tipped onto an end as in Studio. Where a block that lands on a corner comes to rest is matched for nine in ten |
| Collisions between moving parts | Built | Dominoes fall at Studio's pace for 88%. Welded wheels and dumbbells on a ramp drift to another side, 67% |

## Joints and constraints

| Feature | Status | Note |
|---|---|---|
| `Motor6D` | Built | What it holds is of one assembly with its `Part0`, and goes where an [animation](../design/rig-and-animation.md#joints) puts it. In a character it places the limb; see [the character](#characters-and-the-network) |
| `Motor`, `VelocityMotor`, `Rotate`, `RotateP`, `RotateV` | Built | `DesiredAngle`, `CurrentAngle`, `MaxVelocity`, `SetDesiredAngle`. The turning ones are hinges |
| `JointInstance.Active` | Built | |
| Assemblies | Built | Parts rigidly joined are one body |
| `Weld`, `ManualWeld`, `Snap`, `Glue`, `ManualGlue` | Built | `C0`, `C1`, `Enabled`, `Active` |
| `WeldConstraint` | Built | `Part0`, `Part1`, `Enabled`, `Active` |
| `RigidConstraint` | Built | |
| `Attachment` | Built | Its frame, axes and world properties, read and set; nested ones too |
| `Bone` | Built | An attachment that [bends the mesh](../design/meshes.md) it is in, and those joined to that in its `Model`, by its `CFrame` and `Transform` |
| `HingeConstraint` | Built | Free, motor and servo, limits, `Restitution`, `CurrentAngle` |
| `BallSocketConstraint` | Built | Cone and twist limits, `Restitution`, `MaxFrictionTorque` |
| `PrismaticConstraint` | Built | Free, motor and servo, limits, `CurrentPosition` |
| `CylindricalConstraint` | Built | Both axes, `InclinationAngle`, `CurrentAngle`, `CurrentPosition` |
| `UniversalConstraint` | Built | The limit cone |
| `PlaneConstraint` | Built | |
| `RopeConstraint` | Built | `Restitution`, the winch, `CurrentDistance` |
| `RodConstraint` | Built | Both limit angles, `CurrentDistance` |
| `SpringConstraint` | Built | `MaxForce`, length limits, `CurrentLength` |
| `TorsionSpringConstraint` | Built | `MaxTorque`, the limit cone, `Restitution`; `LimitEnabled`, the older name of `LimitsEnabled` |
| `AlignPosition`, `AlignOrientation` | Built | One and two attachments, each `ForceLimitMode`, `RigidityEnabled`, `ReactionForceEnabled` |
| `LinearVelocity`, `AngularVelocity` | Built | Vector, line and plane; each `RelativeTo` |
| `VectorForce`, `Torque`, `LineForce` | Built | |
| `AnimationConstraint` | Built | Kinematic, and by force |
| `NoCollisionConstraint` | Built | |
| `SoftlockServoUponReachingTarget`, `SoftlockAngularServoUponReachingTarget`, `GetDebugAppliedForce`, `GetDebugAppliedTorque` | Not built | Deprecated, and no public page says what they do. The first two are held |
| `Visible` on a constraint or attachment | Built | Drawn in [a look of our own](../design/constraints.md#what-is-drawn) |
| `BodyVelocity`, `BodyPosition`, `BodyGyro`, `BodyAngularVelocity`, `BodyForce`, `BodyThrust` | Built | Move a part as [Studio's do](../design/physics.md#the-older-movers). Every property under both its names, `GetLastForce`, `lastForce`, `ReachedTarget` |
| `RocketPropulsion` | Built | `Fire`, `Abort`, `ReachedTarget` and every property |
| `Explosion` | Built | Throws parts, breaks joints, fires `Hit` and digs a crater in terrain. See [effects](effects.md#explosion) |

## Collision groups

| Member | Status | Note |
|---|---|---|
| `RegisterCollisionGroup`, `UnregisterCollisionGroup`, `RenameCollisionGroup`, `CollisionGroupSetCollidable`, `CollisionGroupsAreCollidable`, `IsCollisionGroupRegistered`, `GetRegisteredCollisionGroups`, `GetMaxCollisionGroups` | Built | On `PhysicsService`, `Workspace` and a `WorldModel`. The server's groups reach each client, which may not change them |
| Groups in the place file | Built | |
| `CreateCollisionGroup`, `RemoveCollisionGroup`, `GetCollisionGroupId`, `GetCollisionGroupName`, `GetCollisionGroups`, `SetPartCollisionGroup`, `CollisionGroupContainsPart` | Built | The older calls |
| `WorldModel.UseWorkspaceCollisionGroups` | Built | |

## Queries

Each is on `Workspace` and on a `WorldModel`, which sees only its own parts. They see each part where the tree has it at that moment.

| Member | Status | Note |
|---|---|---|
| `Raycast` | Built | |
| `Blockcast`, `Spherecast`, `Shapecast` | Built | |
| `GetPartsInPart`, `GetPartBoundsInBox`, `GetPartBoundsInRadius`, `ArePartsTouchingOthers` | Built | |
| `BulkMoveTo` | Built | |
| `RaycastParams`: `FilterDescendantsInstances`, `FilterType`, `AddToFilter`, `ExcludeInstances`, `IncludeInstances`, `IgnoreWater`, `CollisionGroup`, `RespectCanCollide`, `BruteForceAllSlow`, `Margin`, `SizeGradient` | Built | |
| `RaycastResult`: `Instance`, `Position`, `Normal`, `Distance`, `Material` | Built | |
| `OverlapParams`: `FilterDescendantsInstances`, `FilterType`, `AddToFilter`, `ExcludeInstances`, `IncludeInstances`, `MaxParts`, `CollisionGroup`, `RespectCanCollide`, `BruteForceAllSlow`, `Tolerance` | Built | |
| `FindPartOnRay`, `findPartOnRay`, `FindPartOnRayWithIgnoreList`, `FindPartOnRayWithWhitelist` | Built | The older calls. They take a `Ray` |
| `FindPartsInRegion3`, `findPartsInRegion3`, `FindPartsInRegion3WithIgnoreList`, `FindPartsInRegion3WithWhiteList`, `IsRegion3Empty`, `IsRegion3EmptyWithIgnoreList` | Built | |

## Touches

| Member | Status | Note |
|---|---|---|
| `BasePart.Touched`, `TouchEnded` | Built | On both parts, for what physics moves; never for two anchored parts or two of one assembly |
| `StoppedTouching`, `LocalSimulationTouched` | Built | Older names |
| `Humanoid.Touched` | Built | |
| `TouchTransmitter` | Built | A `TouchInterest` in each part listened to |
| `Workspace.TouchesUseCollisionGroups` | Built | |

## Characters and the network

| Feature | Status | Note |
|---|---|---|
| A character against the world | Built | A capsule for the head and torso; its limbs collide where `CanCollide` is on, as does what it holds or wears. See [the character](../design/character.md#the-body) |
| The weight of a character | Built | It presses on the loose part it stands on, lands on or sits in, by what its parts weigh |
| A velocity, a push or an older mover on a character's root part | Built | On the side that moves it |
| A character pushing loose parts | Built | The way it walks or is thrown, up to 8 bodies at once. One that another side simulates moves after the time the word takes to cross, as on Roblox |
| A character carried by a moving floor | Built | A loose part, a conveyor or a turntable; not an anchored part a script moves, as on Roblox |
| Network ownership of loose parts | Built | See [replication](replication.md#network-ownership) |

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `Constraint`, `SlidingBallConstraint`, `BodyMover`, `DynamicRotate`, `ManualSurfaceJointInstance` | Built | What the joints and movers are, for `IsA` |
| `Plane` | Built | The older name of `PlaneConstraint` |
| `JointsService` | Not built | Joins made by dragging parts together, for tools that build. `SetJoinAfterMoveInstance` and its kin are not there |
| `PhysicsActivitySensor` | Not built | On no public page |
