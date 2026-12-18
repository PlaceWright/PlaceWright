# Physics

Part of the [headless core design](../core-design.md): the Rapier world and how it keeps in step with the tree.

`placewright-physics` holds the `PhysicsWorld` trait, `RapierWorld` behind it, and `Physics`, which keeps a world in step with a `DataModel`. No Rapier type crosses the trait: positions and rotations are the core's `CFrame`, vectors are `[f32; 3]`. Lengths are studs, times are seconds, up is +Y.

A body is named by a `BodyId` the caller chooses: `Instance(InstanceId)` for a part, `Free(n)` for a body that belongs to no instance. A character's capsule goes by its root part.

| Method | Behaviour |
|---|---|
| `set_gravity`, `gravity` | The downward acceleration. 196.2 in a new world |
| `set_box(id, BoxDesc)` | Adds a box or replaces the body of that id: `CFrame`, size, fixed or dynamic, whether it collides, and its surface (density, friction, elasticity). A body that stays dynamic keeps its velocity; bodies resting on it are woken |
| `set_capsule(id, CapsuleDesc)` | Adds an upright dynamic capsule that cannot rotate: position, radius, full height, surface. It replaces the body of that id, at rest |
| `remove`, `contains`, `len` | As named |
| `step(dt)` | Advances the simulation |
| `transform`, `set_transform` | A body's `CFrame`. Setting it keeps the velocity |
| `linear_velocity`, `set_linear_velocity` | In studs per second. Setting it wakes the body |
| `set_gravity_scale(id, scale)` | How much of the world's gravity pulls the body: 1 in a new body, 0 for none |
| `is_asleep` | Whether a body has come to rest and is no longer simulated |
| `cast_ray(origin, direction, max_distance, ignore)` | The first body hit: which, how far, where, and the surface normal |
| `cast_ray_where(origin, direction, max_distance, skip)` | The same, passing through every body `skip` says yes to |
| `ground(id, max_distance)` | The body's own shape swept straight down: what it would land on, how far below, and the normal there. A body is grounded when the distance is near zero and the normal points mostly up |

Queries see bodies where they were after the last step, and only bodies that collide. A body that does not collide still has mass and still falls.

## The Rapier world

- `rapier3d` with `enhanced-determinism` and without `parallel` or SIMD: one thread, and the same numbers on every machine and in the browser. The cost is speed: software maths in place of the processor's, and 8-lane SIMD cannot be turned on with it.
- Rapier's tolerances are in metres. A stud is 0.28 m, so the length unit is 1 / 0.28.
- Touching bodies use the mean of their frictions and of their elasticities. A capsule is the exception: the lower of the two is used for both, so a capsule with no elasticity never bounces and one with no friction slides on anything.
- A capsule has continuous collision detection on; boxes do not.
- A size is never less than 0.001 studs, and a body given a position or size that is not a number is not added.

## Keeping it in step with the tree

`Physics::sync(&DataModel)` walks `Workspace`. Every instance whose class derives from `BasePart`, other than `Terrain`, is a box, read from five properties:

| Property | Becomes |
|---|---|
| `CFrame`, `Size` | The box |
| `Anchored` | Fixed if true, dynamic if false |
| `CanCollide` | Whether it collides |
| `CustomPhysicalProperties` | Density, friction and elasticity. Without it the part is Plastic: 0.7, 0.3 and 0.5 |

A part that an enabled `Motor6D` names as its `Part1`, with another part as `Part0`, is no box: it goes where its [joint](rig-and-animation.md#joints) puts it. A part is added when first seen, replaced when any of the five differs from what was last mirrored, and removed when it has left `Workspace` or a joint has taken hold of it. Gravity is `Workspace.Gravity`. The walk compares; it does not listen to signals, so it is the same in deferred and immediate mode.

`Physics::set_claimed(parts)` names the parts something else simulates. They are no boxes and their `CFrame` is not written; the box of a part claimed now is removed at once, so the claimer may use the part's `BodyId` for a body of its own. The [character controller](character.md) claims every part of a character.

`Physics::step(&mut DataModel, dt)` is one scheduler step of physics:

1. `sync`.
2. Step the world 4 times, each by a quarter of `dt`. At 60 scheduler steps a second that is 240 Hz.
3. Write the transform of each unanchored part that moved to its `CFrame`. A part at rest is asleep and is not written.
4. Destroy each unanchored part whose centre is below `Workspace.FallenPartsDestroyHeight`. A body that is not a part is not looked at; a character's is the business of [health and death](players.md#health-and-death).

It runs once per scheduler step, between `Stepped` and `PostSimulation`. The host hands the script runtime a function with `Runtime::set_simulation`, and the runtime calls it there with the tree and the step's length; the player gives it the physics step. A move made by the simulation is written with `DataModel::set_quietly`, which stores the value and queues no events, so `Changed` does not fire for a part that physics moves.

## Ray casts from scripts

- **`Workspace:Raycast(origin, direction, raycastParams)`** casts a ray from `origin` along `direction`, whose length is how far it reaches. It gives nil for no hit, or a read-only table with `Instance`, `Position`, `Normal`, `Distance` and `Material`.
- **`RaycastParams.new()`** gives a table with `FilterDescendantsInstances`, empty, and `FilterType`, `Exclude`. The ray passes through the listed instances and their descendants, or with `Include` through everything else.
- The script crate knows no physics: the host hands it a function with `Runtime::set_raycast`, and without one a ray hits nothing. The player and the command give it `Physics::cast_ray(origin, direction, skip)`, which casts among the bodies that belong to instances.
- A ray sees what the physics world holds: the boxes that collide, and a character as its capsule, reported as its root part.
- The errors are `Argument 1 missing or nil` and `Unable to cast number to Vector3`.
