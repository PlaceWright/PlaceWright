# The terrain place

`fixtures/places/04-terrain/Terrain.rbxlx` is a place with voxel terrain and nothing else but a spawn location, and `record/` beside it holds what Studio reads and ray casts there. Read the record to compare our terrain with Studio's.

## The place

A slab of grass 2048 studs square, from 56 studs below the origin to 8 above, so its top is 10 studs up. Near the origin it has two hills of grass, one with a patch of ice on its side, a pond 30 studs deep filled with water to 4 studs up, and a hollow floored with brick. The spawn location stands on the grass at the origin.

The grid is 512 chunks. Its materials are grass, brick, ice and water.

## The record

| File | Holds |
|---|---|
| `record/voxels.csv` | For each chunk, from `Terrain:ReadVoxelChannels` at 4 studs: how many voxels hold solid, the sum of the solid occupancies and of the liquid occupancies, each occupancy rounded from 255ths, and a hash over every voxel in the file's order, bottom to top, then along Z, then along X: `hash = (hash * 31 + material + solid * 7 + liquid * 13 + index) % 1000003`, where `material` is the number of the solid material's item in `Enum.Material` |
| `record/rays.csv` | For 131 points over the hills, the pond and the patches, where `Workspace:Raycast` straight down finds the ground with `IgnoreWater` on, the material it names there, and the height of the water where it finds water first with `IgnoreWater` off |

## What Studio shows

Found by ray casting in Studio; [the mesh](design/terrain.md#the-mesh) is built to match.

- The ground is 2 studs outside the faces of a full voxel, on every side, with a bevel where two faces meet: under a full voxel whose top is at 8 the ground is at 10.
- A voxel that is partly full under an empty one puts the ground at its centre plus 4 studs times its occupancy, the byte over 256: 26 puts it 2.406 above its voxel's bottom, 102 puts it 3.594 above.
- Where voxels of several materials meet, the eight round a corner choose one, in pairs along X, then Y, then Z: the fuller wins, two alike add up, and a tie goes to the material earlier in `Terrain.Materials`. The choice gives the corner its shape.
- Brick and wood planks are cubes: a corner they choose is where the voxels' faces meet, however full the voxels are, so a block of brick is a box.
- Concrete, pavement and cobblestone are stepped: each corner is where a smooth one would be, moved along each axis to the nearest step either side of where the voxels' faces meet, half way going to the further. Concrete's steps are 2 studs apart, pavement's 1, cobblestone's 0.6. On a slab this shows as a height that jumps with the occupancy: concrete's at bytes 65 and 192, pavement's at 33, 97, 160 and 224, cobblestone's at 33, 71, 109, 148, 186 and 224. All three are lit flat.
- Rock, basalt, ice, slate and cracked lava are rough: each corner moves by a fixed noise for its place, up to 1.2 studs along each axis for rock, 0.8 for basalt, 0.6 for ice and 0.4 for slate and cracked lava, staying within 2 studs of where the voxels' faces meet. The noise is one field over the grid's corners in three dimensions, the same for every material scaled by its amount: each axis a byte spread evenly from -1 to 1, with no likeness between neighbouring corners and no repeat within 60 voxels along X or 25 along Z, all that the scratch area holds. In a playtest rock and basalt are lit flat; ice, slate and cracked lava smoothly.
- Every other material is smooth: the corner is the mean of where the surface crosses the cell's edges.
- Each square face between a solid voxel and an empty one is cut into two triangles along a fixed diagonal, from the corner low on its first axis and high on its second, X before Y before Z. Next to a cube corner the shorter diagonal is taken.
- Full water stops at its voxel's faces.
- Terrain written by a script collides a moment later, not at once.

## The steep faces

Measured in a playtest on ramps of every degree from 50 to 72 and from 114 to 130, facing along an axis and between two, on a cylinder of each material, and on the same ramps dry and standing in water.

- Grass, leafy grass, sand, glacier, sandstone, asphalt, ice and pavement show another image on steep faces: brown soil on grass and leafy grass alike, level ripples with dark hollows on sand, blue ice on glacier, cracks on sandstone, brown earth with pale flakes on asphalt, cyan ice with white frost on ice, and moss over the pavers on pavement. Limestone's and slate's differ from their tops by a shade. The other eleven are the same all round.
- Each corner of the mesh shows one image whole, as it shows one material: the top's where the upward part of its smooth normal is above about 0.4, a slope of 66 degrees, and the sides' below. So near that slope a ramp is banded, whole rows of corners changing, and a rough material such as ice is dappled. With our mesh's normals that bound parts 299 of 313 corners as Studio's do.
- Facing down, grass, leafy grass and glacier keep the side image; the others show the top's again where the normal's upward part is below about -0.6, 53 degrees from straight down: 331 of 344 corners.
- Two images meet across one triangle, 4 studs at most, as two materials do: ragged by the images' own relief at the higher quality levels, an even fade at the lower.
- Only the slope counts. The ramps in water are banded exactly as those out of it, and a gentle grass shore stays grass down to the bed. A pond's edge shows soil because its banks are steep.
- Grass blades stand on slopes up to 45 degrees: full on a ramp of 44, none on one of 46. Between that and 66 degrees the grass image is bare.

## The water

Measured in a playtest from recordings of the pond, and of water against a white wall and in a white pool, at Studio's higher quality levels unless said. The Edit view differs.

- **Swell.** One sine wave running along -X at `WaterWaveSpeed` studs a second, its crests along Z, 85.6 studs long times the square root of `WaterWaveSize`. Its crests rise above the still level by 0.03, 0.15, 0.41, 0.87, 1.16 and 1.47 studs at sizes 0.05, 0.15, 0.25, 0.5, 0.75 and 1. `GlobalWind` does nothing to it.
- **Ripples** are the same at every `WaterWaveSize`. They play in place and repeat every 20 / `WaterWaveSpeed` seconds, stand still at 0, and drift less than a stud a second. Near water's brightness is spread by 11.3 of 255 levels over the surface and 6.5 over time at a point, and the pattern is half unlike itself after 0.17 seconds at speed 10.
- **Soft white patches**, the low sky mirrored off tilted ripples: 8.5% of the surface where banks are mirrored too, 14% where they are not, about 1.7 studs long and 2.5 times longer than wide, none at `WaterReflectance` 0.
- **Glints** of the sun: 1.3% of the pond seen from above, about 0.25 studs across, each lit about 0.13 seconds at speed 10, closer together towards the sun's mirror point, and there at `WaterReflectance` 0.
- **Opacity** does not depend on depth: over a white floor at `WaterTransparency` 0.3 it reads (145, 178, 198) 4 studs deep and (143, 177, 196) 32 deep; at 0, with `WaterReflectance` 0, (18, 115, 143) everywhere. The shore is a hard edge.
- **Banks** are mirrored in islands with sharp edges that change shape. What is under the water is bent by about a stud, in jagged edges that swirl.
- **From below** it is teal, (28, 99, 123), with the bed mirrored and pale ripples, and no sky seen through. There is no fog under water.
- **By quality level**: at the lowest a flat colour with no waves; in the middle swell, ripples, the sky mirrored and glints; at the higher, banks mirrored and what is under it bent as well.

## Swimming

Measured in playtests with a default R15 character, `HipHeight` 2, in still water written beside the place's terrain and in the pond, the root part's `Position`, velocity and state read every step. Heights are of the root part's centre over the still surface, speeds in studs a second at `WalkSpeed` 16 unless said. [Our swimming](design/character.md#swimming) is built to match.

- **Starting and stopping.** Walking in, it swims once the centre is about 1.0 above the surface, 0.83 to 1.1 over the runs. It leaves at 1.2 to 1.45, through `GettingUp`, then `Running`. On a flat bed it stands in water 1.5 to 2.1 deep and swims in 2.5; walking, it swims from 1.9.
- **Treading water** the centre is 0.7 to 0.8 under. From deeper it rises at 4.9, at any `WalkSpeed`.
- **Swimming level** the centre is at the surface, to 0.1 above.

| Swum | Speed |
|---|---|
| Along the surface | 12.4 |
| Level under water | 11.5 to 11.6, rising 1.46; 5.8 at `WalkSpeed` 8, 23.1 at 32; 5.75 with a direction half as long |
| Straight down | 10.1; 21.6 at `WalkSpeed` 32 |
| Straight up | 10.2 to 10.4; 7.2 at `WalkSpeed` 8, 10.3 at 32 |
| 30 and 60 degrees down | 9.96 along and 4.31 down; 5.85 and 8.51 |
| 30, 45 and 60 degrees up | 9.96 along and 7.16 up; 8.1 and 9.6; 5.76 and 9.98 |

- **A direction up to 25 degrees from level** is swum level. So the camera's 15 degrees down at the start does not dive; steeper does, and `Move` with `relativeToCamera` follows the camera's pitch.
- **Starting takes** 0.05 to 0.1 seconds and stopping about 0.1.
- **The body** tips by three quarters of the slope swum at: -60 gives -47 degrees, -30 gives -22, 30 gives 21, 60 gives 42, 90 gives 65 and -90 gives -68. It takes about 0.1 seconds, and it turns with `AutoRotate` off too.
- **`Jump`** less than 4 studs deep leaps out, to 6.1 above the surface, and to between 9.2 and 9.95 when held. Deeper it swims up at 13.4 upright, and 1.7 faster upwards while swimming along.
- **Swimming up at the surface** it stays 0.3 to 0.9 above.
- **Falling in** from 40 studs it goes 8.4 deep, from 5 studs 2.5.
- **With `Swimming` disabled** it is in `Freefall`, sinks at 12.5 at most and moves across at 15.4.
- **`FloorMaterial`** is `Air`, and `MoveDirection` the direction asked for.
- **`Swimming`** fires when the speed has changed by more than a twentieth, and tells 0 under half a stud a second. On entering, it fires before `StateChanged`; ours fires after.
- **The animation** seen from outside is a breaststroke of about one second at 11.5 studs a second, faster with speed: about 1.9 seconds at `WalkSpeed` 8 and 0.5 at 32. Still at the surface it treads water in a cycle of about 3 seconds. One fades into the other over 0.3 to 0.4 seconds.
- **Banks.** It swims out onto ramps of 25 to 65 degrees. A nearly upright lip in the pond's bank holds it, which ours climbs.

`crates/character/tests/all/terrain.rs` holds our character to these.

## The tests

`crates/terrain/tests/all/fixture.rs` reads the place's grid and holds every chunk to `voxels.csv`, which it matches exactly, and the mesh to `rays.csv`: each point away from the ice within 0.02 studs and 0.005 off on average at most, each point within a voxel of the ice within a stud, as our noise is not Studio's, though it is spread as Studio's, 95 in 100 points naming Studio's material, and the water within a quarter stud.

`crates/terrain/tests/all/shape.rs` holds the mesh to what Studio did with voxels written by `Terrain:WriteVoxels` in the scratch area of the place, x 1000 to 1240 and z 700 to 800, and found by `Workspace:Raycast` and by reading the vertices off faces cast at from several sides: the corners where two to four materials meet in a layer, on top and on the walls, and in 24 cells of eight random voxels of four materials; corners of partly full voxels; the steps of each stepped material, on slabs and over a ball of each; how far rough corners move; a block of brick as a box; and where faces are cut. The values are in the test beside each case, with the cells our voting does not yet match named. The place was not saved after those writes.
