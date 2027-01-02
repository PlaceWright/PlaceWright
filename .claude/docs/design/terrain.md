# Terrain

Part of the [headless core design](../core-design.md): the voxel grid, reading the grid a place file stores, the mesh of its surface, and joining three versions of it. What is built of terrain as a whole is in [the feature list](../features/terrain.md).

`placewright-terrain` depends on nothing. It knows no instance: whoever reads the tree hands over the bytes of `Terrain.SmoothGrid` and `Terrain.Materials`, which the tree holds as `Value::Bytes`.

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
| `bases()`, `base(material)`, `set_bases(bases)` | Each [slot's](#material-slots) base material, as the slots last gave them |

A `Material` is the number a file stores, the voxel's [slot](#material-slots): 0 air, 1 water, then the 21 solid materials in the order of `Terrain.MaterialColors`, grass (2) to pavement (22), then 23 to 63 the slots a place sets itself. It gives its name and number in `Enum.Material`; a slot of a place's own is `Grass`, as `ReadVoxels` gives it.

## Writing and what changed

A write changes voxels in place. One that touches a few rows of a packed chunk changes its runs; one that would move many runs unpacks the chunk first. A box that covers a whole chunk swaps the chunk for one run. A voxel is kept in one form: no material without solid, and water as water.

The grid has a revision, a number that only grows, and keeps for each chunk the revision at which its voxels last changed and the one at which its mesh did. A mesh changes when a voxel of the chunk or within two voxels of its sides does, so a write in the middle of a chunk changes one mesh and one at a corner changes eight. A write that leaves every voxel as it was changes nothing.

Whatever follows the grid keeps the revision it last saw. It reads `revision()`, asks `changed_since` or `meshes_changed_since` for the chunks changed after the one it kept, and keeps the new one. A chunk that now holds nothing is among them. Asking costs by how much changed, not by how big the grid is; from revision 0 the answer is every chunk.

`encode_chunks` writes any chunks as a whole grid is written, an empty one too, and `apply` puts them in another grid and takes the empty ones out: that is how a change crosses the wire. `assign` and `apply` count only the chunks that differ as changed.

## The live grid

In a running place the voxels are a `Live`, [kept with](instance-tree.md) the `Terrain` instance as `attached::<RefCell<Live>>`, so physics, drawing, scripts and replication read and write one grid. Once running, that grid is the truth: a write changes it and leaves `SmoothGrid` as it was. Each reader hands the property's bytes to `Live::sync`, which reads them only when they are a value not seen before; a new value replaces the grid. `Live::bytes` gives the grid as a place file stores it, made again only after a change.

The `Live` keeps the terrain's [slots](#material-slots) too, which work the other way: the `Materials` property is the truth. Each reader hands its bytes to `Live::sync_slots`, with `MaterialColors`' colours for a place that stores none, and a script that changes a slot writes `Live::slots_bytes` back to the property, so slots load from a place and reach clients as any property does. `slots_revision()` grows with each change.

The `Live` also keeps what a client was told of [chunks it does not hold](#terrain-not-held): `far()`.

`cargo run --release -p placewright-terrain --example bench` times the grid on a large terrain: making it, its bytes, its meshes and many writes.

## Material slots

A voxel stores its material as a slot, 0 to 63. A `Slots` holds what each is: unset, set to a `SlotLook` (a base material from grass to pavement, the name of a `MaterialVariant` or none, and a colour), or freed. Slot 0 is air and 1 water, and neither can change. Slots 2 to 22 are the defaults, set to themselves in Studio's colours in a new place; setting one restyles that default everywhere. A slot never set cannot be written to a voxel; a freed one can, and is drawn bright purple.

A slot's base is what it is made of: how it collides and what a ray or `FloorMaterial` finds. `Slots::base` gives it, and grass for a freed or unset slot, as Studio's rays find them. The grid keeps every slot's base, given by `Grid::set_bases` when the slots change: `material_near` gives the base, and a slot whose base is brick or wood planks is meshed as cubes. When that changes which slots are cubes every chunk's mesh counts as changed, its voxels not.

### The stored slots

Worked out from the bytes of the terrain place and from `SerializationService:SerializeInstancesAsync` of its `Terrain` after setting and freeing slots in Studio; `Slots::encode` writes the same bytes Studio did.

- A version, 1, and how many slots follow, each a little-endian 32-bit integer.
- For each slot set or freed, in order: its number as a 32-bit integer, its colour as three bytes, its base's number in `Enum.Material` as a 32-bit integer, and the variant's name as a 32-bit length and its bytes.
- A freed slot is stored bright purple (255, 0, 254), as sand, with the name `__RBX_InvalidMaterialVariant__`. A slot not stored is unset.

A place that stores no bytes, as one saved before slots, has the defaults in `MaterialColors`' colours; the class data gives a new terrain none, for that reason, and Studio's colours in `MaterialColors`.

## The stored grid

Worked out from the bytes of [the terrain place](../terrain-place.md) held against what Studio reads there, which the decoder matches exactly.

- Byte 0 is the version, 1. Byte 1 is the chunk's side as a power of two, 5. Any other is refused.
- Then chunks. Each starts with 12 bytes: its place as three big-endian 32-bit integers, X, Y and Z, with their bytes interleaved (the three high bytes first), each the difference from the chunk before.
- Then the chunk's 32768 voxels as runs. A run's first byte holds the material in its low 6 bits; bit 6 says an occupancy byte follows, bit 7 a count byte.
- A voxel with no occupancy byte is full. An occupancy byte `b` is `b + 1` parts in 256.
- A count byte `c` above 0 repeats the voxel `c + 1` times. A count of 0 is one voxel that also holds water, and one more byte follows: the water's occupancy.
- A voxel of material 1 is water alone, and its occupancy is the water's.

## Joining three versions

`join::join(common, ours, theirs)` (`join.rs`) joins what two people made of one terrain, as [the editor's plan](../editor.md#joining-terrain) says. A `Version` is what a place keeps of a terrain: its grid, its slots and `MaterialColors`. The `Join` it gives holds what is settled and the questions.

| Call | Gives |
|---|---|
| `areas()`, `answer_area(index, side)` | The voxels asked about, as `Area`s: `low()`, `high()`, `count()`, `voxels()`, `contains(at)`. A `Side` is `Common`, `Ours` or `Theirs` |
| `slot_questions()`, `answer_slot(index, side)` | The slots asked about, each with what it becomes by each answer |
| `area_answer(index)`, `slot_answer(index)` | The answer a question has, if any |
| `moved()` | The slots of theirs that got another number |
| `open()`, `joined()` | How many questions have no answer, and the joined `Version` once none is left. An answer may be given again, and `joined()` asked again |
| `borders()` | The places to be looked at, by the answers so far |

- **Voxels.** A voxel is joined whole: its material, its solid and its water. A chunk that two versions hold alike is the third's and is shared with it, not copied. Any other is joined run by run.
- **Areas.** Voxels touch by a face, an edge or a corner, since the mesh makes its surface from eight voxels round a point. An area is kept as rows along X over the whole grid, so a chunk's side does not divide it.
- **Borders.** Two voxels that touch are a border when no one of the three versions holds both as they are joined: nobody has seen them side by side. So ours beside theirs is one, and so is an area answered with the common version inside either's work. Only chunks where two versions may meet are looked through.
- **Slots.** A slot set in all three versions, as the defaults are, is joined as two things: its base with its variant, and its colour. Any other is joined whole. A default's colour in `MaterialColors` is joined beside it, and is part of the same question. A slot one side restyled is so for the other side's voxels too.
- **A free slot filled by both sides** with different materials keeps ours, and theirs goes to the lowest slot that no version has set or has voxels of, one never set before one freed. A slot is free only if the common version has no voxel of it, so every voxel that moves was changed already, and none looks changed for having moved. Slots move before voxels are compared, so a voxel both sides painted with one number and two materials is asked about. A script that names a moved slot by its number has to be changed by hand.
- **A slot is asked about** when both sides changed the same thing of it differently, when no slot is free to move to, and when one side freed it while the other made more voxels of it. An answer that would leave voxels of a slot never set makes it a freed one.

The result depends only on the three versions and the answers. With the sides swapped the questions are the same, and mirrored answers give the same terrain, but that the other side's slot moves.

`cargo run --release -p placewright-terrain --example join` times it. On 4096 by 4096 studs of hills, 2294 chunks, with 2048 balls dug or heaped by each side and 497 areas asked about: 58 ms to join, 51 ms for the joined grid and 101 ms for the borders. On 16 times as much ground it is 1.4, 1.1 and 2.0 seconds.

## Terrain not held

A client that streams terrain holds only what is near it, and still draws the rest (`far.rs`). `far::gist(grid, chunk)` is a chunk in voxels 8 times as wide, 4 to a side, each as `mesh_coarse` would take it at `FAR_LEVEL`, 3: the chunk's place in 12 bytes, then runs of equal voxels, 4 bytes each. `far::message` puts gists together under a first byte, `0xFA`, which no stored grid has. A `Far` keeps those it is given. A `Drawn` is the grid to draw: the live grid where the client holds the chunk, else the gist's voxels, so the mesher joins the two as it joins any chunks. Nothing but drawing reads it: a far chunk has no collider, and a ray or a script finds nothing there.

## The mesh

`mesh_chunk` gives a `ChunkMesh`: a `Mesh` of the solid ground and one of the water. A `Mesh` is triangles: each corner's place in studs, its normal, how far up it faces and its material, three corners for each triangle, anticlockwise seen from outside, and each triangle's material.

The surface is a net with one corner in every cell it passes through, where a cell is the cube between the centres of eight neighbouring voxels:

- Along each edge of a cell that joins a voxel with solid in it to one with none, the surface crosses at the solid voxel's occupancy, `s / 256` with 255 as 1: at the empty voxel's centre for a full voxel, nearer the solid one's for less.
- The cell's corner is the mean of its crossings. A chunk is meshed from its own voxels and two more on every side, enough for the faces at its border, so two chunks agree about a corner they share.
- The cell's eight voxels choose its material. They are taken in pairs along X, then the winners of those in pairs along Y, then along Z. A voxel weighs its occupancy byte, 255 counting as 256, and one with no solid takes no part. Two of one material add their weights; of two materials the heavier wins and keeps its own weight, and in a tie the one in the lower slot of `Terrain.Materials` wins.
- The chosen material gives the corner's shape, `Material::shape`, and the grid's `shapes()` gives one for each slot:
  - **Cubic**, brick and wood planks: the corner is the cell's own corner, the point its eight voxels share, however full they are, so a block of them is a box.
  - **Stepped**, concrete, pavement and cobblestone: the mean of the crossings, moved along each axis to the nearest step either side of the cell's own corner, half way between two going to the one further from it. Concrete's steps are 2 studs apart, pavement's 1, cobblestone's 0.6.
  - **Rough**, rock 1.2, basalt 0.8, ice 0.6, slate and cracked lava 0.4: the corner moves by that amount times a fixed noise for its place on the grid, each axis from -1 to 1, and stays within the box a voxel wide round the cell's own corner. The noise is a hash of the corner's place on the grid in three dimensions, the same at every level of detail, each axis a byte `b` spread as `(2b - 255) / 255`, with no likeness between neighbours: Studio's is so, but its hash is not ours. Rock and basalt are lit flat; ice, slate and cracked lava smoothly.
  - **Smooth**, every other material: the mean of the crossings as it is.
- Each edge between a solid voxel and an empty one gives two triangles joining the four cells round it, of the solid voxel's material. The face is cut along a fixed diagonal: from the corner low on the first of its two axes, in X, Y, Z order, and high on the second, to the opposite corner. A face with a cubic corner is cut along the shorter diagonal, the fixed one when they are alike.
- A smooth corner's normal is the sum of the faces that meet at it, each weighing by its area, so the ground is lit smoothly. A face with a cubic or stepped corner, or a corner of a rough material lit flat, has corners of its own with its own normal, so it is lit flat, as Studio lights them. `ups` still gives the upward part of the smooth normal at each, which chooses [the image it shows](rendering.md#terrain).

This puts the ground where [Studio's ray casts](../terrain-place.md#what-studio-shows) find it, except on rough materials, whose noise is not Studio's.

Water is the same net over the voxels that hold water, whatever solid they hold, reaching half as far as the occupancy: full water stops at its voxel's faces. Only its top is to be seen, so ground that touches water is taken to be soaked with it as the water is meshed, and the sides and bottom of the water's net lie under the ground: under water, one voxel down; beside it, up to three voxels out (`SOAKS`), the first whatever it holds and each after only while the ground rises, until it is full. So the top runs on into the bank to where the ground is over it, and does not run out over a flat shore. A soaked voxel's water reaches no further than nine tenths of its own solid, so it does not come out of the far side of a thin bank. Water that meets air has its side there as before. The net is smooth and cut along the shorter diagonal. A change to a voxel in or beside a chunk that holds or has held water marks the meshes of chunks that much further off than the solid net needs.

**Less detail.** `Mesher::mesh_coarse(grid, chunk, level)` meshes a chunk from voxels 2, 4 or 8 times as wide, for ground far away: each level has about a quarter of the triangles of the one before. A wide voxel holds the mean of the voxels it stands for and the material of the fullest, the highest of those alike. The voxels' choice gives a corner its shape as in the full mesh, the cubic corner and the rough box a wide voxel across, but a corner takes the material of its least full wide voxel: a wide voxel full throughout lies under the ground, and the ground shows what its top is made of. A chunk with nothing in it or in the chunk after it along X, Y and Z has no such mesh, as it has no full one: what it would lap over its neighbours they draw themselves. The ground is half a voxel past where solid ends, and half a wide voxel is more, so a wide voxel counts as solid only by what it holds above the difference and one that holds less moves the surface into itself: flat ground stays within a fifth of a stud of where the full mesh has it. Such a mesh reaches one wide voxel past the chunk on every side, lapping over the chunk beside it, whose mesh may be of another level, so no gap shows between them. It is made from voxels up to two wide voxels past the chunk, further than the grid's record of changed meshes reaches: whoever keeps one makes it again when the chunk or any chunk touching it changes.

A chunk's mesh holds the faces between each of its voxels and the next along X, Y and Z, so the chunk before a chunk that holds something has a mesh too. The mesher finds faces a row of voxels at a time, as bits, so a chunk with no surface costs almost nothing. A corner on the border of two chunks is in both meshes, at the same place.

## From a script

`placewright-script` gives the `Terrain` its methods, in `crates/script/src/world/terrain/`. Each hands `SmoothGrid`'s bytes to `Live::sync`, then reads or writes the live grid. What follows is what Studio does, from calls made in the scratch area of [the terrain place](../terrain-place.md); the script tests hold Studio's numbers.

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
- **Wedge**, rising along its frame's Z: every voxel the wedge's box touches, filled `(top − y) / 4 + 0.5`, where `top` is the slope's height at the voxel's side nearer the low end, and no more than the share of the voxel's width that the wedge covers along its own X. A size of 0 or less is refused, `Extents cannot be empty`.
- **Region**: `FillRegion` sets whole voxels, water to water alone and air to nothing, whatever they held.

### Meeting what a voxel holds

A voxel holding only water counts as made of water. With `n` the fill's amount:

- A solid takes the voxel if `n` is at least the voxel's solid, or its water when it has no solid. It keeps the water beside the solid, unless it fills the voxel or the voxel held only water.
- Water raises the voxel's water to `n`; a voxel full of solid takes none.
- Air empties a voxel if `n` is at least its solid, or its water when it has no solid, water and all. Otherwise it lowers that one to what it leaves.
- `WriteVoxels` sets each voxel; a solid less than full written over water alone keeps the water. `WriteVoxelChannels` sets only the channels given, and a full solid drops the water.
- `ReplaceMaterial` changes the material and keeps the amount; from air it fills empty voxels full. Water sits beside a solid that is less than full, so replacing air with water fills it full there too, and replacing water with air takes it from there. Replacing water with a solid turns voxels of water alone. A solid replaced with water leaves as much water as there was solid, whatever water was beside it, and so does `WriteVoxelChannels` when it makes a solid water.

A material terrain cannot be made of, such as `Plastic`, is grass. `GetMaterialColor` and `SetMaterialColor` refuse air and water, and read and write `MaterialColors`; see [material slots](#slots-from-a-script) for what else `SetMaterialColor` does.

### Regions

A region covers voxels from the one holding its low corner, as many along each axis as there are between the voxels holding its two corners, so it need not lie on the grid. More than 4194304 voxels, or a high corner below the low one, is refused. Resolution must be 4. `ReadVoxels` and `ReadVoxelChannels` give arrays indexed `[x][y][z]` from 1, with `Size`; `ReadVoxels` gives water alone as `Water` and `ReadVoxelChannels` gives it as `Air` with its water in `LiquidOccupancy`.

`WorldToCellPreferSolid` and `WorldToCellPreferEmpty` give the voxel holding the point if it is solid, or empty, as asked; else the nearest of its 26 neighbours that is, the first along X, then Y, then Z of those equally near; else the voxel holding the point. Water alone counts as solid. A place too far for a 16-bit number wraps round, here and in `WorldToCell`, `CellCenterToWorld` and `CellCornerToWorld`.

### Slots from a script

What Studio does, from calls in the terrain place; the script tests hold its messages and results.

- `GetMaterialSlot(i)` gives the base's `Enum.Material` item, the variant's name and the colour, or nil for a slot unset or freed. Air and water give themselves, an empty name and black. `SetMaterialSlot(i, base, variant, colour)` and `ResetMaterialSlot(i)` set and free a slot, and write `Materials`. A slot's number is rounded half up, so 2.5 is 3; one outside 0 to 63 is refused, `slotIndex is out of range`.
- `SetMaterialSlot` refuses slots 0 and 1, `Air and water slots cannot be set`; a base of air or water, `Custom air and water slots cannot be set`; one terrain cannot be made of, `baseMaterial is not a terrain material`; and a variant no `MaterialVariant` under `MaterialService` has with that base, `MaterialVariant 'name' not found for the specified base material`. The colour is clamped. A slot loses the name, and keeps its base and colour, when its variant is destroyed, moved out of the service, renamed or given another base, unless another variant fits; one that comes back is not found again. `ResetMaterialSlot` refuses 0 and 1, `Air and water slots cannot be reset`; freeing a slot never set leaves it unset.
- The `SolidMaterialIndex` channel of `ReadVoxelChannels` gives each voxel's slot. Written with `WriteVoxelChannels`, each value is a number or a string that reads as one, cut to a whole number, checked in order before anything is written: `SolidMaterialIndex value must be a number, got string`, `SolidMaterialIndex value -1 out of range [0, 255]`, `Out-of-bounds slot index can not be written` for 64 to 255, and `Empty slot can not be written` for a slot never set. Slot 1 writes water. With `SolidMaterial` in the same write it is refused, `Cannot specify both SolidMaterial and SolidMaterialIndex in the same write`.
- `ReadVoxels` and the `SolidMaterial` channel give a slot of a place's own as `Grass`. `ReplaceMaterial` and the fills write and match the default slots only, so they leave a custom slot alone, whatever its base. `SetMaterialColor` sets the default slot's colour as well as `MaterialColors`; `SetMaterialSlot` on a default leaves `MaterialColors` as it was. **Proposed:** that last, not tried in Studio.

`MaterialService`'s methods are in `crates/script/src/world/materials.rs`. `GetBaseMaterialOverride` and `SetBaseMaterialOverride` read and write the service's property for the material, such as `RockName`, which holds the material's own name until set and is not checked against the variants there are. A material with no such property is refused, `GetBaseMaterialOverride failed: Material 'Neon' is not supported.` `GetMaterialVariant(material, name)` gives the first `MaterialVariant` under the service of that name and base, or nil.

### Cells and copies

`crates/script/src/world/cells.rs` has the copying of a box and the methods from before voxels held amounts. All of it is as Studio answered.

- `CopyRegion(Region3int16)` gives a `TerrainRegion` with no parent, both corners counted in. It stores the corners as `ExtentsMin` and `ExtentsMax` and the voxels as `SmoothGrid`, so a clone is a copy too. `PasteRegion(region, corner, pasteEmptyCells)` puts the lowest corner at `corner`; an empty voxel of the copy empties one there only when asked.
- `GetCell` reads the shape from the amount of solid: `Solid` from 214, `InverseCornerWedge` from 129, `VerticalWedge` from 86, `CornerWedge` from 44, and an empty cell below. The orientation is always `NegZ`. Water alone reads as a `Solid` cell of `Water`. A material without a cell material of its own reads as `Grass`.
- `SetCell` and `SetCells` write 255 for `Solid`, 171 for `InverseCornerWedge`, 128 for either wedge and 86 for `CornerWedge`; water is always full. `SetWaterCell` makes the voxel full water, and `GetWaterCell` always gives `None` and `NegX`.
- `AutowedgeCell` and `AutowedgeCells` change nothing, and the first gives false.
