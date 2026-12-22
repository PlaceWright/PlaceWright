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

## The tests

`crates/terrain/tests/fixture.rs` reads the place's grid and holds every chunk to `voxels.csv`, which it matches exactly, and the mesh to `rays.csv`: each point away from the ice within 0.02 studs and 0.005 off on average at most, each point within a voxel of the ice within a stud, as our noise is not Studio's, though it is spread as Studio's, 95 in 100 points naming Studio's material, and the water within a quarter stud.

`crates/terrain/tests/shape.rs` holds the mesh to what Studio did with voxels written by `Terrain:WriteVoxels` in the scratch area of the place, x 1000 to 1240 and z 700 to 800, and found by `Workspace:Raycast` and by reading the vertices off faces cast at from several sides: the corners where two to four materials meet in a layer, on top and on the walls, and in 24 cells of eight random voxels of four materials; corners of partly full voxels; the steps of each stepped material, on slabs and over a ball of each; how far rough corners move; a block of brick as a box; and where faces are cut. The values are in the test beside each case, with the cells our voting does not yet match named. The place was not saved after those writes.
