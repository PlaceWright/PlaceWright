# Terrain

Part of the [headless core design](../core-design.md): the voxel grid, reading the grid a place file stores, and the mesh of its surface. What is built of terrain as a whole is in [the feature list](../features/terrain.md).

`placewright-terrain` depends on nothing. It knows no instance: a host reads `Terrain.SmoothGrid` from the tree, which holds it as `Value::Bytes`, and hands the bytes over.

## The grid

A voxel is a cube 4 studs wide: voxel `[0, 0, 0]` runs from the origin to 4 studs along each axis. A `Voxel` holds a `Material`, how much of the voxel is solid and how much is water, each in 255ths: 0 for none, 255 for full. That is what Studio's `ReadVoxelChannels` gives, times 255. A voxel can hold both, as at a shore.

A `Grid` keeps voxels in chunks of 32 a side, 128 studs, each named by its place among chunks. A `Chunk` holds its voxels as runs of equal voxels, in the file's order: bottom to top, then along Z, then along X. A chunk with nothing in it is not kept.

| Call | Gives |
|---|---|
| `Grid::decode(bytes)` | The grid a place file stores. No bytes is an empty grid; bytes that do not read are a `DecodeError`, never a panic |
| `chunks()`, `chunk(at)` | The chunks that hold anything |
| `voxel(at)`, `voxel_at(point)` | One voxel, by its place among voxels or by a point in studs |
| `material_near(point)` | The solid material at a point on the surface: the nearest solid voxel's |
| `meshed_chunks()` | The chunks that have a mesh |
| `mesh_chunk(&grid, chunk)` | That chunk's [meshes](#the-mesh) |

A `Material` is the number a file stores: 0 air, 1 water, then the 21 solid materials in the order of `Terrain.MaterialColors`, grass (2) to pavement (22). It gives its name and number in `Enum.Material`.

## The stored grid

Worked out from the bytes of [the terrain place](../terrain-place.md) held against what Studio reads there, which the decoder matches exactly.

- Byte 0 is the version, 1. Byte 1 is the chunk's side as a power of two, 5. Any other is refused.
- Then chunks. Each starts with 12 bytes: its place as three big-endian 32-bit integers, X, Y and Z, with their bytes interleaved (the three high bytes first), each the difference from the chunk before.
- Then the chunk's 32768 voxels as runs. A run's first byte holds the material in its low 6 bits; bit 6 says an occupancy byte follows, bit 7 a count byte.
- A voxel with no occupancy byte is full. An occupancy byte `b` is `b + 1` parts in 256.
- A count byte `c` above 0 repeats the voxel `c + 1` times. A count of 0 is one voxel that also holds water, and one more byte follows: the water's occupancy.
- A voxel of material 1 is water alone, and its occupancy is the water's.

## The mesh

`mesh_chunk` gives a `ChunkMesh`: a `Mesh` of the solid ground and one of the water. A `Mesh` is triangles: each corner's place in studs, its normal and its material, three corners for each triangle, anticlockwise seen from outside, and each triangle's material.

The surface is a net with one corner in every cell it passes through, where a cell is the cube between the centres of eight neighbouring voxels:

- Along each edge of a cell that joins a voxel with solid in it to one with none, the surface crosses at the solid voxel's occupancy: at the empty voxel's centre for a full voxel, nearer the solid one's for less.
- A voxel of brick or wood planks always reaches half way, so its surface is its faces.
- The cell's corner is the mean of its crossings. Its normal is the sum of the faces that meet at it, each weighing by its area, so the ground is lit smoothly. A chunk is meshed from its own voxels and two more on every side, enough for the faces at its border, so two chunks agree about a corner they share.
- Each edge between a solid voxel and an empty one gives two triangles joining the four cells round it, cut along the shorter diagonal, of the solid voxel's material.

This puts the ground where [Studio's ray casts](../terrain-place.md#what-studio-shows) find it.

Water is the same net over the voxels that hold water, whatever solid they hold, reaching half as far as the occupancy: full water stops at its voxel's faces. It has faces under the ground too, wherever water meets a voxel with none.

A chunk's mesh holds the faces between each of its voxels and the next along X, Y and Z, so the chunk before a chunk that holds something has a mesh too. A corner on the border of two chunks is in both meshes, at the same place.
