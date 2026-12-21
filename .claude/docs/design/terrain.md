# Terrain

Part of the [headless core design](../core-design.md): the voxel grid, reading the grid a place file stores, and the mesh of its surface. What is built of terrain as a whole is in [the feature list](../features/terrain.md).

`placewright-terrain` depends on nothing. It knows no instance: whoever reads the tree hands over the bytes of `Terrain.SmoothGrid`, which the tree holds as `Value::Bytes`.

## The grid

A voxel is a cube 4 studs wide: voxel `[0, 0, 0]` runs from the origin to 4 studs along each axis. A `Voxel` holds a `Material`, how much of the voxel is solid and how much is water, each in 255ths: 0 for none, 255 for full. That is what Studio's `ReadVoxelChannels` gives, times 255. A voxel can hold both, as at a shore.

A `Grid` keeps voxels in chunks of 32 a side, 128 studs, each named by its place among chunks. A `Chunk` holds its voxels as runs of equal voxels, in the file's order: bottom to top, then along Z, then along X. A chunk with nothing in it is not kept. A chunk with more than 8192 runs is kept unpacked, every voxel by itself, and packed again when runs would hold it; at most 256 chunks stay unpacked.

| Call | Gives |
|---|---|
| `Grid::decode(bytes)` | The grid a place file stores. No bytes is an empty grid; bytes that do not read are a `DecodeError`, never a panic |
| `chunks()`, `chunk(at)` | The chunks that hold anything |
| `voxel(at)`, `voxel_at(point)` | One voxel, by its place among voxels or by a point in studs |
| `material_near(point)` | The solid material at a point on the surface: the nearest solid voxel's |
| `read(low, high, each)` | Every voxel of a box of voxels |
| `set(at, voxel)`, `fill(low, high, voxel)`, `edit(low, high, each)`, `clear()` | [Writes](#writing-and-what-changed): one voxel, a box of one voxel, a box changed voxel by voxel, everything |
| `encode()`, `encode_chunks(chunks)`, `apply(bytes)`, `assign(grid)` | The grid or some of its chunks as [bytes](#the-stored-grid), and taking chunks or a whole grid in |
| `revision()`, `changed_since(r)`, `meshes_changed_since(r)` | [What changed](#writing-and-what-changed) |
| `mesh_chunk(&grid, chunk)`, `Mesher::mesh` | That chunk's [meshes](#the-mesh). A `Mesher` is kept to mesh many chunks without asking for memory each time |

A `Material` is the number a file stores: 0 air, 1 water, then the 21 solid materials in the order of `Terrain.MaterialColors`, grass (2) to pavement (22). It gives its name and number in `Enum.Material`.

## Writing and what changed

A write changes voxels in place. One that touches a few rows of a packed chunk changes its runs; one that would move many runs unpacks the chunk first. A box that covers a whole chunk swaps the chunk for one run. A voxel is kept in one form: no material without solid, and water as water.

The grid has a revision, a number that only grows, and keeps for each chunk the revision at which its voxels last changed and the one at which its mesh did. A mesh changes when a voxel of the chunk or within two voxels of its sides does, so a write in the middle of a chunk changes one mesh and one at a corner changes eight. A write that leaves every voxel as it was changes nothing.

Whatever follows the grid keeps the revision it last saw. It reads `revision()`, asks `changed_since` or `meshes_changed_since` for the chunks changed after the one it kept, and keeps the new one. A chunk that now holds nothing is among them. Asking costs by how much changed, not by how big the grid is; from revision 0 the answer is every chunk.

`encode_chunks` writes any chunks as a whole grid is written, an empty one too, and `apply` puts them in another grid and takes the empty ones out: that is how a change crosses the wire. `assign` and `apply` count only the chunks that differ as changed.

## The live grid

In a running place the voxels are a `Live`, [kept with](instance-tree.md) the `Terrain` instance as `attached::<RefCell<Live>>`, so physics, drawing, scripts and replication read and write one grid. Once running, that grid is the truth: a write changes it and leaves `SmoothGrid` as it was. Each reader hands the property's bytes to `Live::sync`, which reads them only when they are a value not seen before; a new value replaces the grid. `Live::bytes` gives the grid as a place file stores it, made again only after a change.

`cargo run --release -p placewright-terrain --example bench` times the grid on a large terrain: making it, its bytes, its meshes and many writes.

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

**Less detail.** `Mesher::mesh_coarse(grid, chunk, level)` meshes a chunk from voxels 2, 4 or 8 times as wide, for ground far away: each level has about a quarter of the triangles of the one before. A wide voxel holds the mean of the voxels it stands for and the material of the fullest. The ground is half a voxel past where solid ends, and half a wide voxel is more, so a wide voxel counts as solid only by what it holds above the difference and one that holds less moves the surface into itself: flat ground stays within a fifth of a stud of where the full mesh has it. Such a mesh reaches one wide voxel past the chunk on every side, lapping over the chunk beside it, whose mesh may be of another level, so no gap shows between them. It is made from voxels up to two wide voxels past the chunk, further than the grid's record of changed meshes reaches: whoever keeps one makes it again when the chunk or any chunk touching it changes.

A chunk's mesh holds the faces between each of its voxels and the next along X, Y and Z, so the chunk before a chunk that holds something has a mesh too. The mesher finds faces a row of voxels at a time, as bits, so a chunk with no surface costs almost nothing. A corner on the border of two chunks is in both meshes, at the same place.

## From a script

`placewright-script` gives the `Terrain` its methods, in `crates/script/src/terrain.rs`. Each hands `SmoothGrid`'s bytes to `Live::sync`, then reads or writes the live grid. What follows is what Studio does, from calls made in the scratch area of [the terrain place](../terrain-place.md); the script tests hold Studio's numbers.

`Region3`, `Region3int16` and `Vector3int16` are `Value::Other` holding the `rbx_types` value, as the place loader keeps them. `Region3:ExpandToGrid(r)` moves the low corner down and the high corner up to multiples of `r`. `MaxExtents` is -32000 to 32000 voxels on each axis.

### Amounts

The grid's occupancy byte `s` reads as `s / 255` from `ReadVoxelChannels` and as `s / 256` from `ReadVoxels`, which gives 1 for 255. Writes round an amount `q` differently by method, as Studio's results show:

| Written by | Kept as |
|---|---|
| `FillBlock`, `FillBall`, `FillWedge` | `round(q × 255) + 1`, at most 255 |
| `FillCylinder`, `WriteVoxels` | `ceil(q × 255)` |
| `WriteVoxelChannels` | `floor(q × 255)` |
| Water a fill puts beside solid | `round(q × 255)` |
| What air leaves | `round((1 − q) × 256)` |

### Shapes

A fill is one `edit` over the box of voxels the shape may touch, each voxel's amount worked out at its centre. An upright `FillBlock` of a solid or of air fills the voxels wholly inside it with one `fill`, and edits only the shell.

- **Block**: the voxel's centre in the block's own axes; along each axis, how much of the voxel's 4 studs the block covers; the least of the three. Only voxels within the block's box along the world's axes are touched, so the voxels off a turned block's corners are not.
- **Ball**: `(radius − distance) / 4 + 0.5`, so half full where the surface crosses the centre. A negative radius is not refused.
- **Cylinder**, along its frame's Y: only voxels whose centre is within its height, which counts whole; then `(radius − distance from the axis) / 4`.
- **Wedge**, rising along its frame's Z: every voxel the wedge's box touches, filled `(top − y) / 4 + 0.5`, where `top` is the slope's height at the voxel's side nearer the low end.
- **Region**: `FillRegion` sets whole voxels, water to water alone and air to nothing, whatever they held.

### Meeting what a voxel holds

A voxel holding only water counts as made of water. With `n` the fill's amount:

- A solid takes the voxel if `n` is at least the voxel's solid, or its water when it has no solid. It keeps the water beside the solid, unless it fills the voxel or the voxel held only water.
- Water raises the voxel's water to `n`; a voxel full of solid takes none.
- Air empties a voxel if `n` is at least its solid, or its water when it has no solid, water and all. Otherwise it lowers that one to what it leaves.
- `WriteVoxels` sets each voxel; a solid less than full written over water alone keeps the water. `WriteVoxelChannels` sets only the channels given, and a full solid drops the water.
- `ReplaceMaterial` changes the material and keeps the amount; from air it fills empty voxels full.

A material terrain cannot be made of, such as `Plastic`, is grass. `GetMaterialColor` and `SetMaterialColor` refuse air and water, and read and write `MaterialColors`.

### Regions

A region covers voxels from the one holding its low corner, as many along each axis as there are between the voxels holding its two corners, so it need not lie on the grid. More than 4194304 voxels, or a high corner below the low one, is refused. Resolution must be 4. `ReadVoxels` and `ReadVoxelChannels` give arrays indexed `[x][y][z]` from 1, with `Size`; `ReadVoxels` gives water alone as `Water` and `ReadVoxelChannels` gives it as `Air` with its water in `LiquidOccupancy`.

`WorldToCellPreferSolid` and `WorldToCellPreferEmpty` give the voxel holding the point if it is solid, or empty, as asked; else the nearest of its 26 neighbours that is; else the voxel holding the point.
