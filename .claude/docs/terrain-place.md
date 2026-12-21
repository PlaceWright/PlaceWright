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
- A voxel that is partly full under an empty one puts the ground at its centre plus 4 studs times its occupancy.
- Brick and wood planks are cubes: the ground is at their voxels' faces, however full the voxels are.
- Slate, rock, basalt, cracked lava, cobblestone and ice are rough: the ground is up to 0.6 studs off where an even material has it. Concrete and pavement differ too, concrete with its top at the voxel's face.
- Full water stops at its voxel's faces.
- Terrain written by a script collides a moment later, not at once.

## The tests

`crates/terrain/tests/fixture.rs` reads the place's grid and holds every chunk to `voxels.csv`, which it matches exactly, and the mesh to `rays.csv`: each point within a stud, 0.2 studs off on average at most (0.06 now), and the water within a quarter stud.
