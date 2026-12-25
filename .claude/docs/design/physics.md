# Physics

Part of the [headless core design](../core-design.md): the Rapier world and how it keeps in step with the tree.

`placewright-physics` holds the `PhysicsWorld` trait, `RapierWorld` behind it, and `Physics`, which keeps a world in step with a `DataModel`. No Rapier type leaves the crate: positions and rotations are the core's `CFrame`, vectors are `[f32; 3]`. Lengths are studs, times are seconds, up is +Y.

A body is named by a `BodyId` the caller chooses: `Instance(InstanceId)` for a part, `Free(n)` for a body that belongs to no instance. A character's capsule goes by its root part.

| Method | Behaviour |
|---|---|
| `set_gravity`, `gravity` | The downward acceleration. 196.2 in a new world |
| `set_box(id, BoxDesc)` | Adds a part or replaces the body of that id: `CFrame`, size, [shape](#shapes), fixed or dynamic, whether it collides, and its surface (density, friction, elasticity and their weights). A body that stays dynamic keeps its velocity; bodies resting on it are woken |
| `set_capsule(id, CapsuleDesc)` | Adds an upright dynamic capsule that cannot rotate: position, radius, full height, surface. It replaces the body of that id, at rest |
| `set_meshes(id, Vec<MeshDesc>)` | Adds a fixed body made of surfaces of triangles in world space, each with its own surface, or replaces the body of that id with it. It is solid from both sides. A mesh with no triangle, a corner that is not a number or an index out of range is left out |
| `set_assembly(members)` | Makes one body of several parts, as [welds](constraints.md#welded-parts) do. Each part's id then names the whole body for motion, and itself for where it is |
| `set_joint(id, JointDesc, wake)`, `remove_joint(id)` | A joint between two bodies: two frames and what each of the six axes may do |
| `set_passing(pairs)` | The pairs of parts that pass through each other |
| `set_groups(masks)`, `set_group(id, group)` | Which collision groups collide, and the one a body is in |
| `share_hulls(hulls)` | The hulls of [meshes](#meshes) a part's description names |
| `set_belt(id, linear, angular)` | Has a fixed body's surface carry what touches it |
| `contacts(wanted)` | Which parts touched in the last step, where, how hard and over what area |
| `is_near(id, form, within)`, `meets(id, form, direction, reach, margin)` | Whether a solid is near a body, and where one sent on its way meets it: how [queries](#queries) ask about the terrain |
| `add_force(id, force, point, torque)` | Pushes a body in the next step only |
| `center_of_mass`, `turned_by(id, axis)` | A body's centre of mass, and how readily it turns |
| `set_limbs(id, limbs)`, `set_collides(id, collides)`, `set_mass(id, mass)` | What a character's body carries besides its own shape, whether that shape collides, and what the whole weighs |
| `set_riders(riders)` | What rides on bodies, each with its mass, as a box somewhere on one, and its solids. A solid's part answers for the body that carries it |
| `remove`, `contains`, `len` | As named |
| `step(dt)` | Advances the simulation |
| `transform`, `set_transform` | A body's `CFrame`. Setting it keeps the velocity |
| `linear_velocity`, `set_linear_velocity` | In studs per second. Setting it wakes the body |
| `angular_velocity`, `set_angular_velocity` | In radians per second about the world's axes. Setting it wakes the body |
| `motion`, `mass` | Whether a body moves, and a moving one's mass: its volume times its density |
| `set_gravity_scale(id, scale)` | How much of the world's gravity pulls the body: 1 in a new body, 0 for none |
| `set_push(id, force, torque, drag)` | A steady push held at every step until set again: a force through the body's position, a turn about it, and how fast its velocities fall away, per second. It does not wake a body asleep. [Water](#water) pushes with it |
| `wake` | Wakes a body asleep |
| `is_asleep` | Whether a body has come to rest and is no longer simulated |
| `cast_ray(origin, direction, max_distance, ignore)` | The first body hit: which, how far, where, and the surface normal |
| `cast_ray_where(origin, direction, max_distance, skip)` | The same, passing through every body `skip` says yes to |
| `ground(id, max_distance)` | The body's own shape swept straight down: what it would land on, how far below, and the normal there. A body is grounded when the distance is near zero and the normal points mostly up |
| `sweep(id, offset, direction, max_distance, skip)` | The body's own shape, moved by `offset`, swept along `direction`, passing through every body `skip` says yes to: what it meets first |

These see bodies where they were after the last step, and only bodies that collide; the character controller and the terrain use them. A body that does not collide still has mass and still falls. What scripts ask is answered from [the parts index](#the-parts-index).

## The files

| File | Holds |
|---|---|
| `world.rs` | The trait and what crosses it |
| `rapier.rs`, `rapier/` | `RapierWorld`. `api.rs` has the trait's methods, `body.rs` makes bodies, `bounce.rs` what struck, `surfaces.rs` how touching surfaces rub and carry, `figure.rs` what a character's body carries, `joint.rs`, `force.rs` and `look.rs` as named |
| `sync.rs`, `mirror.rs` | `Physics`: bringing the world up to date with the tree, and one body of it |
| `step.rs` | A step: what moved is written back to the tree, and what fell or touched is told |
| `solids/` | [The parts index](#the-parts-index): what a part is made of, joints, queries and touches |
| `lookup.rs`, `parts.rs`, `answers.rs` | [Queries](#queries), what a part is a member of, and `Answers`, which gives both to scripts |
| `shape.rs` | The solids of parts, and the hulls of [meshes](#meshes) |
| `assembly.rs`, `constraint/`, `movers.rs` | [Welds and constraints](constraints.md), and [the older movers](#the-older-movers) |
| `terrain/`, `buoyancy.rs` | [The terrain](#terrain) and [its water](#water) |
| `load.rs` | `press` and `set_riders`: what [characters](character.md#weight-and-pushing) do to the parts under them |
| `air.rs` | [Air](#air) |
| `controllers.rs`, `sensors.rs`, `ladder.rs`, `vehicles.rs` | [Controllers and sensors](controllers.md) |

## The Rapier world

- `rapier3d` with `enhanced-determinism` and without `parallel` or SIMD: one thread, and the same numbers on every machine and in the browser. The cost is speed: software maths in place of the processor's, and 8-lane SIMD cannot be turned on with it.
- Rapier's tolerances are in metres. A stud is 0.28 m, so the length unit is 1 / 0.28.
- Touching bodies use the mean of their frictions and of their elasticities, each counted by its weight: (a × weight a + b × weight b) / (weight a + weight b), as Roblox documents. A capsule is the exception: the lower of the two is used for both, so a capsule with no elasticity never bounces and one with no friction slides on anything.
- The bounce is ours, not Rapier's: Rapier is given no elasticity. After each step, every pair of surfaces that pressed on each other in it and were closing faster than 3 studs a second is pushed apart, to part at the pair's elasticity times the speed it closed at. Slower than that, surfaces meet and stay, as Studio's do. Rapier's own bounce pushes at each point of a contact in turn, once, and left a block that landed flat turning.
  - Bounces of one step that bear on each other are gone over until they agree, so two wheels of one axle that land together leave it level.
  - A cylinder that strikes along its round side is pushed through a point nearer the middle of what it struck, by as much of half its length as it is off that middle for the other's half length. Studio's record shows it; it is what tips a dropped cylinder onto an end.
  - The push goes through the point of what struck that is nearest under the lighter body's centre of mass.
  - Where that centre is over what struck, the body landed flat. Its bodies first take back the velocities they had before the step, because Rapier's stop of such a landing also leaves it turning, and a cylinder dropped on its end fell over. Friction then takes from their slide across each other what it takes in a blow of that push, through the centres of mass, so nothing turns.
- A cylinder's contacts on its round side are moved to under its axis before they are solved. Rapier keeps a contact point from step to step while a pair has hardly moved, so a rolling cylinder's point trailed behind its axis, where the floor's push turned it further: a cylinder set down at rest crept off and gathered speed.
- A body's turning falls away by 0.0513 a second, whatever it touches, and its going along by nothing: both are read from Studio's record. A ball that rolls slows by the share of its motion that is turning.
- Contacts answer at a natural frequency of 45 and part bodies by up to 30 length units a second, stiffer than Rapier's own, and none is kept from step to step. These come nearest Studio's record.
- A capsule has continuous collision detection on; parts do not.
- A size is never less than 0.001 studs, and a body given a position or size that is not a number is not added.

## Keeping it in step with the tree

`Physics::sync(&DataModel)` walks `Workspace`. Every instance whose class derives from `BasePart`, other than `Terrain`, is a body, read from these properties. [The terrain](#terrain) has a body of its own.

| Property | Becomes |
|---|---|
| `CFrame`, `Size` | Where the body is, and the box its [shape](#shapes) fills |
| `Shape`, and the class | The [shape](#shapes) |
| `Anchored` | Fixed if true, dynamic if false |
| `Massless`, `RootPriority` | What a part weighs in an assembly, and which part is its root |
| `CanCollide`, `CollisionGroup` | Whether it collides, and with what |
| `CollisionFidelity`, `MeshContent` | The [hulls](#meshes) a `MeshPart` collides as |
| `CustomPhysicalProperties` | Density, friction, elasticity and the two weights |
| `Material` | The same five numbers where there are no custom ones, those of the part's `MaterialVariant` first, or if it states none those of the variant that [overrides](../features/parts.md#materialvariant-and-materialservice) the material: what `PhysicalProperties.new(material)` gives in Studio, by the material's name. A material not in the table is Plastic: 0.7, 0.3, 0.5, 1 and 1 |
| `AssemblyLinearVelocity`, `AssemblyAngularVelocity` | The velocities a part starts with. A file stores them as `Velocity` and `RotVelocity`. In a script those are of one place: `Velocity` reads how fast the part's own position moves, and setting either goes by the root part's position and not the centre of mass. On an anchored part they move its surface and not the part |

A part an enabled `Motor6D` or `Motor` holds is of one body with the other, at the place the [joint](rig-and-animation.md#joints) puts it; one held to a character's limb is no box. A part is added when first seen, replaced when any of these differs from what was last mirrored, and removed when it has left `Workspace`. When only places changed the body is moved and not replaced. Gravity is `Workspace.Gravity`. Welds and constraints are read in the same walk; see [constraints](constraints.md). The walk compares; it does not listen to signals, so it is the same in deferred and immediate mode.

`Physics::set_claimed(parts)` names the parts something else simulates. They are no boxes and their `CFrame` is not written; the box of a part claimed now is removed at once, so the claimer may use the part's `BodyId` for a body of its own. The [character controller](character.md) claims every part of a character. Of the claimed parts only the one with the claimer's body leads what is [welded](constraints.md#welded-parts) to it, as a limb a `Motor6D` holds does; any other claimed part welded to one of these follows it.

`Physics::step(&mut DataModel, dt)` is one scheduler step of physics:

1. Turn each `Motor` with further to go, `sync`, then [water's push](#water) on each part in it.
2. Step the world 4 times, each by a quarter of `dt`, with the [constraints](constraints.md#a-step-of-a-constraint) and [older movers](#the-older-movers) worked out before each, and what struck noted after each. At 60 scheduler steps a second that is 240 Hz.
3. Write the transform of each unanchored part that moved to its `CFrame`, and its velocities to `AssemblyLinearVelocity` and `AssemblyAngularVelocity` when they changed. A part at rest is asleep and is not written, but for its velocities once, as zero.
4. Destroy each unanchored part whose centre is below `Workspace.FallenPartsDestroyHeight`, unless `FallHeightEnabled` is off, and each `Model` that leaves with no part. A body that is not a part is not looked at; a character's is the business of [health and death](players.md#health-and-death).

It runs once per scheduler step, between `Stepped` and `PostSimulation`. The host hands the script runtime a function with `Runtime::set_simulation`, and the runtime calls it there with the tree and the step's length; the player gives it the physics step. A move made by the simulation is written with `DataModel::set_quietly`, which stores the value and queues no events, so `Changed` does not fire for a part that physics moves.

Setting `Anchored` from a script makes the next `sync` replace the body: an anchored part stops where it is, and one let go falls from rest. A velocity a script writes to an unanchored part's `AssemblyLinearVelocity` or `AssemblyAngularVelocity`, one that is not what physics last wrote there, is given to its body.

A part a script puts somewhere by its `CFrame` takes its assembly along at once: the script crate asks `PartWorld::moved_along` and writes the others quietly. By its `Position` or a turn it moves alone, and `reseat` has a `WeldConstraint` hold it where it then is; a weld with offsets puts it back.

## The parts index

`Solids` in `solids/` keeps every part under `Workspace` as the tree has it now: its solid, its settings and its box in a bounding volume tree (`parry`'s `Bvh`). It holds what the Rapier world does not: parts that do not collide, a character's limbs, and a client's parts between the server's words.

It follows the tree by a journal of its own (`DataModel::follow`), so bringing it up to date costs by what changed and not by the size of the place, and a query between two steps sees what a script has just moved. It also keeps the joints between parts, for assemblies, `GetJoints`, `IsGrounded` and the like.

A `WorldModel` a script asks about has an index of its own, let go when nobody has asked for 120 steps. Its parts are not in the world and do not move by themselves.

## Queries

`Physics::cast`, `cast_shape` and `overlapping` answer rays, sent shapes and overlaps, from the index for parts, the Rapier world for [the terrain](#terrain) and the grid for [its water](#water). `placewright_core::world` has the words both sides use: `Filter`, `Probe`, `Sending`, `Overlap`, `PartHit` and the trait `PartWorld`. The script crate knows no physics: the host gives it an `Answers` with `Runtime::set_world`, and without one nothing is found.

- A query passes through what it starts in.
- A ray sees a part whose `CanQuery` or `CanCollide` is on; with `RespectCanCollide`, one whose `CanCollide` is on. The group it asks as must collide with the part's.
- A block may be sent 512 studs wide, a ball 256 in radius, and either 1024 studs far, as the public pages say; past that the call fails.
- A shape that grows by `SizeGradient` is found by halving between where it is clear and where it meets.
- **Proposed:** the water a sent shape meets is what is in the way of the foremost point of its middle; an overlap finds the `Terrain` where its ground is and not its water; a group nobody registered meets everything; two solids overlap once they reach 0.005 studs into each other, so that what rests on something is not in it.

## Touches

A part whose `Touched` or `TouchEnded` something listens to holds a `TouchTransmitter` named `TouchInterest`, and so does each limb of a character whose `Humanoid.Touched` is listened to. Only parts that hold one are looked at, so a place with no listener pays nothing.

`Physics::touch` runs once a step, after the world has moved and limbs are where their joints put them, and before `PostSimulation`:

- A pair counts if one of the two is listened to, both have `CanTouch`, they are not of one assembly and not both held still. With `Workspace.TouchesUseCollisionGroups` their groups must collide too.
- It begins when the two are within 0.02 studs, 0.1 for a limb, whose capsule and not itself is what stands on the floor. It begins too when they struck and parted within the step, or when a fast part went through the other.
- It ends when a step in which either moved finds them apart, or when one is gone.
- Both parts are told, then the `Humanoid` of a limb.
- **Proposed:** a client finds touches of its own among all the parts it sees move, its server's too, so a local script on a falling crate hears of it; parts a `NoCollisionConstraint` keeps apart still touch; a part listened to while it is already in contact is told of that contact.

`BindToCollisionSummaries` has the contacts of its part at each of the 4 steps kept, and calls back once a scheduler step in which there were any.

## Collision groups

`placewright_core::collision` reads and writes `Workspace.CollisionGroupData`, the property a place file keeps them in and replication sends: up to 32 groups, each with a mask of those it collides with. The Rapier world tests the masks itself. A character's capsule is of its root part's group.

## The older movers

`movers.rs` pulls the assembly of the part a mover is in before each of the 4 steps, with its own `P`, `D` and most force. The laws are those measured in Studio, but for `RocketPropulsion`'s, which are **Proposed**. In all of them a heavy part moves as a light one does, and only the most force or torque tells them apart:

| Mover | Does |
|---|---|
| `BodyVelocity`, `BodyAngularVelocity` | Reaches its goal in one step, as far as `MaxForce` or `MaxTorque` allows. `P` does nothing |
| `BodyPosition` | Accelerates by `P` × the distance − `D` × the speed, with gravity taken off, so it does not sag |
| `BodyGyro` | Turns faster by (`P` × the sine of the angle − `D` × the turning) / 4 |

The pull is worked out from where the step will leave the body, so a strong one settles on its goal and does not shoot past it. A mover works on the side that simulates its part.

A `Motor` turns its part by at most `MaxVelocity` radians each scheduler step. `Rotate`, `RotateP` and `RotateV` are hinges, the last two driven at the speed of the face they are on.

## Terrain

The `Terrain` under `Workspace` is one fixed body, `BodyId::Instance` of the `Terrain`: the surface of its [live grid](terrain.md#the-live-grid), as a [`Mesher`](terrain.md#the-mesh) shapes it.

- The body is made of pieces, one for each chunk, each holding one surface of triangles for each material, made of that material: its friction, elasticity and their weights come from the same table as a part's, by the material's name in `Enum.Material`, or from the `CustomPhysicalProperties` of the variant that overrides it in `MaterialService`. A slot of the place's own goes by its base in the table, whatever its variant or an override says, as the public page on custom terrain materials has it. When an override or a slot changes, the chunks that hold the material are built again. `PhysicsWorld::set_piece` replaces one piece and leaves the rest; a body with no surface left in any piece is removed.
- `sync` hands the grid the bytes of `SmoothGrid` with `Live::sync`, then asks `meshes_changed_since` the revision it kept for the chunks whose mesh changed, and builds again only those, the oldest change first. A body not there yet, on the first sync or for another `Terrain`, is built whole. Once it is there, a sync builds at most `TERRAIN_CHUNKS_PER_SYNC` (32) chunks and leaves the rest for the next, so a large write is felt a few frames later, as in Studio, never as one long frame. A chunk whose mesh can hold no ground, because neither it nor the chunk after it along an axis holds solid, is emptied without meshing.
- A write through the live grid, by a script or replication, reaches the body the same way: nothing reads `SmoothGrid` again. An empty grid, bytes that do not read as one among them, takes the body away at once; a `Terrain` that leaves `Workspace` takes its body with it.
- A host with a clock of its own can take the building over: after `leave_terrain_to_host()`, `sync` only notes which chunks wait, new body or not, and `build_terrain(&DataModel, more)` brings the terrain up to date and builds waiting chunks, the oldest first, for as long as `more` says so, asked before each, and returns how many still wait. A [client](client-and-server.md#one-frame-of-both-sides) does this, so a large terrain is built over many frames under a budget of the host's clock instead of in its first step: a generated terrain of 32 by 32 chunks, rolling ground a chunk deep, takes about 4 s to build in a release build and 5 s in a debug one. A game server builds as above.
- A body of pieces is fixed, so its colliders are given no mass: otherwise Rapier works out the body's mass again from every triangle of every piece at the first step after a piece is added, which took about 165 ms after the generated terrain above was built.
- `terrain_chunk_builds()` counts chunks built, and `terrain_chunks_waiting()` those left for a later sync or build.
- Water is no part of it: nothing collides with water. [Water](#water) pushes parts and stops rays by other means.
- Flat ground is merged before Rapier sees it. Each pair of triangles that makes a square one voxel wide across an axis, on the grid of voxel corners, is gathered by its plane, and each plane's squares are merged into rectangles by a greedy pass. The terrain place's million triangles become about 23,000. Building the body there takes about 0.13 s in a release build, nearly all of it meshing; building one chunk again after a small write takes about 0.3 ms. Debug builds optimise `placewright-terrain` and `placewright-physics` for this: unoptimised, meshing the place took over 3 s, and building the generated terrain above 15 s rather than 5.
- `Physics::terrain_materials()` gives a `TerrainMaterials`, which names the `Enum.Material` item at a point on the surface: the material of the nearest solid voxel, by `Grid::material_near` on the live grid, so it sees a write before the body does. `PartHit` carries it as `material` for a ray that hits the terrain. The [character controller](character.md) reads `FloorMaterial` from it.

`crates/physics/tests/all/terrain.rs` holds the body to [the terrain place](../terrain-place.md): a ray straight down at each point of Studio's `rays.csv` lands within a stud of where Studio's did, 0.06 studs off on average, and names Studio's material at 129 of the 131 points. It also writes to the live grid and checks that only the chunks it changed are built again, that many chunks written at once drain over several syncs, and that emptying or digging through the grid lets rays pass. `time_a_small_write`, ignored by default, times a chunk built again.

### Water

Water is read from the live grid's liquid occupancy, never meshed. A voxel holding water fills a box about its centre: towards a neighbour that also holds water the box reaches the voxel's face, and towards one with none it reaches half the voxel's width times the occupancy, so full water stops at its faces. That is the water mesh less its rounded edges. `sync` follows which chunks hold water from the grid's `changed_since`, the same record the solid ground is built from, so water written to the live grid counts from the next sync, all of it at once.

- **Rays.** `Physics::cast_ray_with(origin, direction, skip, ignore_water)` is `Workspace:Raycast` with `RaycastParams.IgnoreWater`. When it is false the ray walks the voxels along its path, crossing each chunk with no water in one stride, and stops where it enters water before anything solid: the hit names the `Terrain`, `Enum.Material.Water`, and the face of the box it entered by. A ray that starts in water meets it only where it enters it again; a ray that skips the `Terrain` skips its water. `Physics::cast_ray` is the same with `ignore_water` false, Roblox's default. A terrain with no water costs a ray nothing.
- **Floating.** Before the world steps, each moving part whose box reaches a chunk holding water is tested at up to 4 points along each of its axes, one for every 2 studs: each point stands for an equal share of the part's box, and is wet by how much of that share's upright span is in water there, read voxel by voxel up its column. Water pushes up on each point with the weight of water, density `WATER_DENSITY` (1), in that point's share of the part's volume, so a part tips to float as it would; a ball and a cylinder are pushed through their centre. A part less dense than water floats with that share of itself under the surface, and a denser one sinks. Water also slows it: its velocities fall away at `WATER_DRAG` (10 a second) times how much of it is wet times water's density over its own, as Rapier damping. The push and the drag go to the body with `set_push`, so a part that comes to rest afloat sleeps, and a part asleep is not tested again until the water of its chunk changes, which wakes it. A part leaving the water, or water leaving it, takes the push away.
- **Cost.** A terrain with no water costs nothing: no point is tested and no voxel read. Neither does a part whose box reaches no chunk with water. `Physics::water_work()` counts points tested and voxels read. 100 blocks of 4 studs, all awake in water, take 800 points and 2,800 voxel reads, about 0.03 ms a step in a release build (`time_the_water_on_a_hundred_blocks`, ignored by default, in the crate's own tests).
- `Physics::terrain_water()` gives a `TerrainWater` while any chunk holds water: `surface_over(point)`, the height of the water's surface over a point in it, and `wet_fraction`. The [character controller](character.md#swimming) swims by it.

`crates/physics/tests/all/water.rs` holds it to the terrain place: a ray down at each point of `rays.csv` over the pond stops within a quarter stud of the water Studio found, at 4, and with `IgnoreWater` finds the ground under it; a ray from under the water finds nothing above. Wood and plastic blocks float with 0.35 and 0.7 of their height under, a metal one sinks to the bottom, and the floating ones fall asleep. On a grid made in the test, water written to the live grid stops rays and lifts a block from the floor after the next sync, lower water lowers it, and drained it settles on the floor again; a terrain with no water, and parts far from the pond, cost nothing.

## Air

Where `Workspace.FluidForces` is `Experimental`, `air.rs` pushes on each loose part whose `EnableFluidForces` is on, before each of the 4 steps. **Proposed**, as the public pages name the settings and give no law:

- Each flat piece of a part's outside that meets the air is pushed by half the air's density, its area, the speed of the air and the share of that speed that comes straight at it. Faces turned away feel nothing. So a cube is held back about as much as a real one, a falling plate comes to a steady speed, and a tilted one glides. A cylinder counts as 16 sides and a ball is worked out whole.
- A push is held under what would turn a part back within a step, so thick air stops a light part and never throws it.
- Density thins with height to 5% at 100,000 studs, as documented.
- `GlobalWind` is the air's own speed. `AirTurbulenceIntensity` adds three sizes of eddy, up to that share of the wind, and in still air up to about 19 studs a second.
- Air wakes a part it pushes with more than 5% of the part's weight.

With `FluidForces` off none of this is read. Characters feel no air.

## Shapes

`placewright_core::part::PartShape` is a part's solid, shared with the renderer: a `WedgePart` is a wedge and a `CornerWedgePart` a corner wedge; a `Part` is what its `Shape`, an item of `PartType`, names; anything else, a `TrussPart` among them, is a block. A `MeshPart` and a union are blocks until [their mesh](#meshes) is given. Each is laid out along the part's own axes as Studio's ray casts and masses show it, which is where these come from:

| Shape | Solid | Collider |
|---|---|---|
| Block | The box | A cuboid |
| Ball | A sphere as wide as the part's shortest side | A ball |
| Cylinder | Round about the part's X axis, as long as `Size.X` and as wide as the shorter of `Size.Y` and `Size.Z` | A cylinder, turned from Rapier's Y onto X. A prism of 128 sides in its place rests as well but loses speed at every side as it rolls, and stops in a third of the distance |
| Wedge | The bottom and the back (+Z) face are whole; the slope runs from the bottom of the front (-Z) edge to the top of the back. Half the box | The convex hull of its six corners |
| CornerWedge | A pyramid on the whole bottom whose peak stands over the corner at +X and -Z: its right and front faces are triangles. A third of the box | The convex hull of its five corners |

A body's mass is its own volume times the density, so plastic parts weigh what `GetMass` gives in Studio for every shape. Balls and cylinders roll, and slow by [the turning they lose](#the-rapier-world).

### Meshes

A `MeshPart` collides by its `CollisionFidelity`: `Box` as its box, `Hull` as the convex hull of its mesh, `Default` as up to 24 hulls that follow its hollows, and `PreciseConvexDecomposition` as up to 48 from a grid twice as fine. **Proposed:** the hulls are cut by `parry`'s V-HACD, a published method; Studio's own cuts are not public, so a mesh's hollows are followed about as closely and not in the same places. A hull keeps at most 96 corners. The hulls are cut once for each mesh and fidelity and stretched to each part's size. A union is the same, by the mesh it was [made into](meshes.md#unions).

**Mass** (`bulk.rs`). A `MeshPart` or a union weighs what its mesh encloses, the same at every `CollisionFidelity`, as measured in Studio: never more than its box, and a twentieth of it for a mesh that encloses nothing. Where the place file holds `UnscaledVolume` and the numbers beside it, those are used instead, as Studio does. Where neither makes a sound solid, it weighs what its hulls do.

The physics reads no files. `Physics::wanted_meshes()` names the meshes parts need, and `give_mesh` takes one, or word that it cannot be had; until then the part is its box. `placewright_simulation::MeshFeed` fetches them from the pack for a host, one to a call since cutting takes a while. The client, the game server and `placewright-cli run` each run one, over their own pack, or over the `assets` folder beside a place file played with no pack and the unions of that place. Both sides' packs carry meshes for this.

## Against Studio

`crates/physics/tests/all/studio_record.rs` plays each of [the physics places](../physics-places.md) and holds every loose part to Studio's record of it, for as long as Studio's own recordings agree about that part. Each station's test names the share of its parts that must match; raise a share when physics comes nearer.

The tests of what scripts ask and set are in `crates/simulation/tests`: queries, touches, groups, parts, movers, meshes, characters, and a client beside its server.
