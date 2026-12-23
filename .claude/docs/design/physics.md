# Physics

Part of the [headless core design](../core-design.md): the Rapier world and how it keeps in step with the tree.

`placewright-physics` holds the `PhysicsWorld` trait, `RapierWorld` behind it, and `Physics`, which keeps a world in step with a `DataModel`. No Rapier type crosses the trait: positions and rotations are the core's `CFrame`, vectors are `[f32; 3]`. Lengths are studs, times are seconds, up is +Y.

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
| `add_force(id, force, point, torque)` | Pushes a body in the next step only |
| `center_of_mass`, `turned_by(id, axis)` | A body's centre of mass, and how readily it turns |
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

Queries see bodies where they were after the last step, and only bodies that collide. A body that does not collide still has mass and still falls.

## The Rapier world

- `rapier3d` with `enhanced-determinism` and without `parallel` or SIMD: one thread, and the same numbers on every machine and in the browser. The cost is speed: software maths in place of the processor's, and 8-lane SIMD cannot be turned on with it.
- Rapier's tolerances are in metres. A stud is 0.28 m, so the length unit is 1 / 0.28.
- Touching bodies use the mean of their frictions and of their elasticities, each counted by its weight: (a × weight a + b × weight b) / (weight a + weight b), as Roblox documents. A capsule is the exception: the lower of the two is used for both, so a capsule with no elasticity never bounces and one with no friction slides on anything.
- The bounce is ours, not Rapier's: Rapier is given no elasticity. After each step, every pair of surfaces that pressed on each other in it and were closing faster than 20 studs a second is pushed apart, once, to part at the pair's elasticity times the speed it closed at. Slower than that, surfaces meet and stay, as Studio's do. Rapier's own bounce pushes at each point of a contact in turn, once, and left a block that landed flat turning.
  - The push goes through the point of what struck that is nearest under the lighter body's centre of mass.
  - Where that centre is over what struck, the body landed flat. Its bodies first take back the velocities they had before the step, because Rapier's stop of such a landing also leaves it turning, and a cylinder dropped on its end fell over. Friction then takes from their slide across each other what it takes in a blow of that push, through the centres of mass, so nothing turns.
- A cylinder's contacts on its round side are moved to under its axis before they are solved. Rapier keeps a contact point from step to step while a pair has hardly moved, so a rolling cylinder's point trailed behind its axis, where the floor's push turned it further: a cylinder set down at rest crept off and gathered speed.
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
| `CanCollide` | Whether it collides |
| `CustomPhysicalProperties` | Density, friction, elasticity and the two weights |
| `Material` | The same five numbers where there are no custom ones: what `PhysicalProperties.new(material)` gives in Studio, by the material's name. A material not in the table is Plastic: 0.7, 0.3, 0.5, 1 and 1 |
| `AssemblyLinearVelocity`, `AssemblyAngularVelocity` | The velocities a part starts with. A file stores them as `Velocity` and `RotVelocity`, which are [views](values-and-class-data.md#linked-properties) of these |

A part that an enabled `Motor6D` names as its `Part1`, with another part as `Part0`, is no box: it goes where its [joint](rig-and-animation.md#joints) puts it. A part is added when first seen, replaced when any of these differs from what was last mirrored, and removed when it has left `Workspace` or a joint has taken hold of it. Gravity is `Workspace.Gravity`. Welds and constraints are read in the same walk; see [constraints](constraints.md). The walk compares; it does not listen to signals, so it is the same in deferred and immediate mode.

`Physics::set_claimed(parts)` names the parts something else simulates. They are no boxes and their `CFrame` is not written; the box of a part claimed now is removed at once, so the claimer may use the part's `BodyId` for a body of its own. The [character controller](character.md) claims every part of a character. Of the claimed parts only the one with the claimer's body leads what is [welded](constraints.md#welded-parts) to it, as a part a `Motor6D` holds does; any other claimed part welded to one of these follows it.

`Physics::step(&mut DataModel, dt)` is one scheduler step of physics:

1. `sync`, then [water's push](#water) on each part in it.
2. Step the world 4 times, each by a quarter of `dt`, with the [constraints](constraints.md#a-step-of-a-constraint) worked out before each. At 60 scheduler steps a second that is 240 Hz.
3. Write the transform of each unanchored part that moved to its `CFrame`, and its velocities to `AssemblyLinearVelocity` and `AssemblyAngularVelocity` when they changed. A part at rest is asleep and is not written, but for its velocities once, as zero.
4. Destroy each unanchored part whose centre is below `Workspace.FallenPartsDestroyHeight`. A body that is not a part is not looked at; a character's is the business of [health and death](players.md#health-and-death).

It runs once per scheduler step, between `Stepped` and `PostSimulation`. The host hands the script runtime a function with `Runtime::set_simulation`, and the runtime calls it there with the tree and the step's length; the player gives it the physics step. A move made by the simulation is written with `DataModel::set_quietly`, which stores the value and queues no events, so `Changed` does not fire for a part that physics moves.

Setting `Anchored` from a script makes the next `sync` replace the body: an anchored part stops where it is, and one let go falls from rest. A velocity a script writes to an unanchored part's `AssemblyLinearVelocity` or `AssemblyAngularVelocity`, one that is not what physics last wrote there, is given to its body.

## Terrain

The `Terrain` under `Workspace` is one fixed body, `BodyId::Instance` of the `Terrain`: the surface of its [live grid](terrain.md#the-live-grid), as a [`Mesher`](terrain.md#the-mesh) shapes it.

- The body is made of pieces, one for each chunk, each holding one surface of triangles for each material, made of that material: its friction, elasticity and their weights come from the same table as a part's, by the material's name in `Enum.Material`. `PhysicsWorld::set_piece` replaces one piece and leaves the rest; a body with no surface left in any piece is removed.
- `sync` hands the grid the bytes of `SmoothGrid` with `Live::sync`, then asks `meshes_changed_since` the revision it kept for the chunks whose mesh changed, and builds again only those, the oldest change first. A body not there yet, on the first sync or for another `Terrain`, is built whole. Once it is there, a sync builds at most `TERRAIN_CHUNKS_PER_SYNC` (32) chunks and leaves the rest for the next, so a large write is felt a few frames later, as in Studio, never as one long frame. A chunk whose mesh can hold no ground, because neither it nor the chunk after it along an axis holds solid, is emptied without meshing.
- A write through the live grid, by a script or replication, reaches the body the same way: nothing reads `SmoothGrid` again. An empty grid, bytes that do not read as one among them, takes the body away at once; a `Terrain` that leaves `Workspace` takes its body with it.
- A host with a clock of its own can take the building over: after `leave_terrain_to_host()`, `sync` only notes which chunks wait, new body or not, and `build_terrain(&DataModel, more)` brings the terrain up to date and builds waiting chunks, the oldest first, for as long as `more` says so, asked before each, and returns how many still wait. A [client](client-and-server.md#one-frame-of-both-sides) does this, so a large terrain is built over many frames under a budget of the host's clock instead of in its first step: a generated terrain of 32 by 32 chunks, rolling ground a chunk deep, takes about 4 s to build in a release build and 5 s in a debug one. A game server builds as above.
- A body of pieces is fixed, so its colliders are given no mass: otherwise Rapier works out the body's mass again from every triangle of every piece at the first step after a piece is added, which took about 165 ms after the generated terrain above was built.
- `terrain_chunk_builds()` counts chunks built, and `terrain_chunks_waiting()` those left for a later sync or build.
- Water is no part of it: nothing collides with water. [Water](#water) pushes parts and stops rays by other means.
- Flat ground is merged before Rapier sees it. Each pair of triangles that makes a square one voxel wide across an axis, on the grid of voxel corners, is gathered by its plane, and each plane's squares are merged into rectangles by a greedy pass. The terrain place's million triangles become about 23,000. Building the body there takes about 0.13 s in a release build, nearly all of it meshing; building one chunk again after a small write takes about 0.3 ms. Debug builds optimise `placewright-terrain` and `placewright-physics` for this: unoptimised, meshing the place took over 3 s, and building the generated terrain above 15 s rather than 5.
- `Physics::terrain_materials()` gives a `TerrainMaterials`, which names the `Enum.Material` item at a point on the surface: the material of the nearest solid voxel, by `Grid::material_near` on the live grid, so it sees a write before the body does. `PartHit` carries it as `material` for a ray that hits the terrain. The [character controller](character.md) reads `FloorMaterial` from it.

`crates/physics/tests/terrain.rs` holds the body to [the terrain place](../terrain-place.md): a ray straight down at each point of Studio's `rays.csv` lands within a stud of where Studio's did, 0.06 studs off on average, and names Studio's material at 129 of the 131 points. It also writes to the live grid and checks that only the chunks it changed are built again, that many chunks written at once drain over several syncs, and that emptying or digging through the grid lets rays pass. `time_a_small_write`, ignored by default, times a chunk built again.

### Water

Water is read from the live grid's liquid occupancy, never meshed. A voxel holding water fills a box about its centre: towards a neighbour that also holds water the box reaches the voxel's face, and towards one with none it reaches half the voxel's width times the occupancy, so full water stops at its faces. That is the water mesh less its rounded edges. `sync` follows which chunks hold water from the grid's `changed_since`, the same record the solid ground is built from, so water written to the live grid counts from the next sync, all of it at once.

- **Rays.** `Physics::cast_ray_with(origin, direction, skip, ignore_water)` is `Workspace:Raycast` with `RaycastParams.IgnoreWater`. When it is false the ray walks the voxels along its path, crossing each chunk with no water in one stride, and stops where it enters water before anything solid: the hit names the `Terrain`, `Enum.Material.Water`, and the face of the box it entered by. A ray that starts in water meets it only where it enters it again; a ray that skips the `Terrain` skips its water. `Physics::cast_ray` is the same with `ignore_water` false, Roblox's default. A terrain with no water costs a ray nothing.
- **Floating.** Before the world steps, each moving part whose box reaches a chunk holding water is tested at up to 4 points along each of its axes, one for every 2 studs: each point stands for an equal share of the part's box, and is wet by how much of that share's upright span is in water there, read voxel by voxel up its column. Water pushes up on each point with the weight of water, density `WATER_DENSITY` (1), in that point's share of the part's volume, so a part tips to float as it would; a ball and a cylinder are pushed through their centre. A part less dense than water floats with that share of itself under the surface, and a denser one sinks. Water also slows it: its velocities fall away at `WATER_DRAG` (10 a second) times how much of it is wet times water's density over its own, as Rapier damping. The push and the drag go to the body with `set_push`, so a part that comes to rest afloat sleeps, and a part asleep is not tested again until the water of its chunk changes, which wakes it. A part leaving the water, or water leaving it, takes the push away.
- **Cost.** A terrain with no water costs nothing: no point is tested and no voxel read. Neither does a part whose box reaches no chunk with water. `Physics::water_work()` counts points tested and voxels read. 100 blocks of 4 studs, all awake in water, take 800 points and 2,800 voxel reads, about 0.03 ms a step in a release build (`time_the_water_on_a_hundred_blocks`, ignored by default, in the crate's own tests).
- `Physics::terrain_water()` gives a `TerrainWater` while any chunk holds water: `surface_over(point)`, the height of the water's surface over a point in it, and `wet_fraction`. The [character controller](character.md#swimming) swims by it.

`crates/physics/tests/water.rs` holds it to the terrain place: a ray down at each point of `rays.csv` over the pond stops within a quarter stud of the water Studio found, at 4, and with `IgnoreWater` finds the ground under it; a ray from under the water finds nothing above. Wood and plastic blocks float with 0.35 and 0.7 of their height under, a metal one sinks to the bottom, and the floating ones fall asleep. On a grid made in the test, water written to the live grid stops rays and lifts a block from the floor after the next sync, lower water lowers it, and drained it settles on the floor again; a terrain with no water, and parts far from the pond, cost nothing.

## Shapes

`placewright_core::part::PartShape` is a part's solid, shared with the renderer: a `WedgePart` is a wedge and a `CornerWedgePart` a corner wedge; a `Part` is what its `Shape`, an item of `PartType`, names; anything else, a `TrussPart` among them, is a block. Each is laid out along the part's own axes as Studio's ray casts and masses show it, which is where these come from:

| Shape | Solid | Collider |
|---|---|---|
| Block | The box | A cuboid |
| Ball | A sphere as wide as the part's shortest side | A ball |
| Cylinder | Round about the part's X axis, as long as `Size.X` and as wide as the shorter of `Size.Y` and `Size.Z` | A cylinder, turned from Rapier's Y onto X. A prism of 128 sides in its place rests as well but loses speed at every side as it rolls, and stops in a third of the distance |
| Wedge | The bottom and the back (+Z) face are whole; the slope runs from the bottom of the front (-Z) edge to the top of the back. Half the box | The convex hull of its six corners |
| CornerWedge | A pyramid on the whole bottom whose peak stands over the corner at +X and -Z: its right and front faces are triangles. A third of the box | The convex hull of its five corners |

A body's mass is its own volume times the density, so plastic parts weigh what `GetMass` gives in Studio for every shape. Balls and cylinders roll: Rapier has no rolling resistance, so a ball on the flat rolls on until friction elsewhere stops it.

## Against Studio

`crates/physics/tests/studio_record.rs` plays each of [the physics places](../physics-places.md) and holds every loose part to Studio's record of it, for as long as Studio's own recordings agree about that part. Each station's test names the share of its parts that must match; raise a share when physics comes nearer.

## Ray casts from scripts

- **`Workspace:Raycast(origin, direction, raycastParams)`** casts a ray from `origin` along `direction`, whose length is how far it reaches. It gives nil for no hit, or a read-only table with `Instance`, `Position`, `Normal`, `Distance` and `Material`.
- **`RaycastParams.new()`** gives a table with `FilterDescendantsInstances`, empty, and `FilterType`, `Exclude`. The ray passes through the listed instances and their descendants, or with `Include` through everything else.
- The script crate knows no physics: the host hands it a function with `Runtime::set_raycast`, and without one a ray hits nothing. The player and the command give it `Physics::cast_ray(origin, direction, skip)`, which casts among the bodies that belong to instances.
- A ray sees what the physics world holds: the boxes that collide, the [terrain](#terrain) and [its water](#water), and a character as its capsule, reported as its root part. A ray that enters water gives the `Terrain` and `Water`. A ray that hits the terrain gives the `Terrain` as `Instance` and the hit voxel's material as `Material`; for a part, `Material` is the part's own. The host passes the terrain's material as `RaycastHit::material`.
- The errors are `Argument 1 missing or nil` and `Unable to cast number to Vector3`.
