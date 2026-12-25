# Terrain

The detail of the Terrain row of the [feature list](index.md). How it is built is in [the terrain design](../design/terrain.md); how near it is to Studio is in [the terrain place](../terrain-place.md).

Each line is Built, Partial or Not built, as in the feature list. The lists hold every property and method of `Terrain`, `MaterialVariant`, `TerrainDetail`, `TerrainRegion` and `MaterialService` that the public documentation gives, and what its terrain guides describe.

## The voxels

| Feature | Status | Note |
|---|---|---|
| Reading `Terrain.SmoothGrid` from a place | Built | Matches what Studio reads from the terrain place exactly |
| Solid materials, grass to pavement | Built | |
| Occupancy | Built | In 255ths, as `ReadVoxelChannels` gives |
| Water, and water with solid in one voxel | Built | |
| `Terrain.PhysicsGrid` | Built | Kept as the place stores it. It is what Studio saves for its own physics, which no page describes and no script sees; collision here is made from the voxels |
| Writing voxels: one, a box, or a box changed voxel by voxel | Built | In the grid; a write records which chunks and which meshes it changed |
| Writing a grid, or some of its chunks, back to bytes | Built | Reads back as the same voxels |

## The surface

| Feature | Status | Note |
|---|---|---|
| The mesh of the ground | Built | Within a stud of Studio's ray casts on the terrain place, 0.06 studs off on average |
| Brick and wood planks as cubes | Built | |
| Rough materials: slate, rock, basalt, cracked lava, ice | Built | Each lattice point is pushed about, as far as measured in Studio, by a noise of our own: Studio's is not known, so a point is up to a stud from Studio's, and some corners where three or more materials meet as equals [take another of them](../design/to-verify.md) |
| Concrete, pavement and cobblestone | Built | Flattened into steps, by the amounts measured in Studio |
| The mesh of water | Built | |
| Less detail far away | Built | Beyond 384, 768 and 1536 studs of the camera a chunk is meshed with voxels 2, 4 and 8 times as wide. The distances are ours, not compared with Studio |
| Meshing only what changed | Built | A write meshes the chunks whose surface it changed, about half a millisecond each |

## Collision

| Feature | Status | Note |
|---|---|---|
| Parts on terrain | Built | Loose parts land, rest and slide on it |
| Characters on terrain | Built | They stand, walk up hills and are held back by `MaxSlopeAngle` |
| `Workspace:Raycast` against terrain | Built | Gives the `Terrain` and the material of the voxel hit; matches Studio's record of the terrain place within a stud |
| Friction and elasticity by material | Built | From the same table parts use, or those of the `MaterialVariant` that overrides the material |
| `Humanoid.FloorMaterial` on terrain | Built | Read under the middle of the character, not at the point it touches |
| Rays and water: `RaycastParams.IgnoreWater` | Built | A ray stops at water and names it, or passes through when asked to |
| Water pushing parts | Built | Parts float or sink by their density and are slowed; how much is ours, [not compared with Studio](../design/to-verify.md) |
| Swimming | Built | A character in water swims, floats, dives, leaps and walks out [as Studio's does](../terrain-place.md#swimming), its body lying along the way it swims, with a stroke and treading water; `SetStateEnabled` can turn it off. Its capsule stays upright |
| Rebuilding only the chunks that changed | Built | A write rebuilds the colliders of the chunks whose surface it changed, at most 32 chunks a step and the rest in the steps after |

## Drawing

| Feature | Status | Note |
|---|---|---|
| The ground, with an image for each material | Built | Our own images, one tile to 16 studs, projected along the three axes, their colours measured against Studio's playtest. Steep faces of grass, leafy grass, sand, glacier, sandstone, asphalt, ice and pavement show [another image](../terrain-place.md#the-steep-faces), from the slope Studio does; limestone's and slate's, a shade apart, are not made |
| Blending where materials meet | Built | A narrow, ragged edge |
| `MaterialColors` | Built | Tints the material's image |
| Light, shadows on and from terrain, haze | Built | Lit as parts are |
| Drawing only what changed and what is in view | Built | A changed chunk is meshed and sent to the graphics card by itself, at most 16 a frame and the nearest the camera first; chunks out of view, or out of the light's reach for shadows, are not drawn |
| Relief of each material | Built | Each material has a normal and a roughness image of its own, and a `MaterialVariant` its own, drawn within 110 studs. Cracked lava glows |
| Less tiling far away | Built | Each image is mixed with a larger copy of itself as distance grows |
| Water: `WaterColor`, `WaterTransparency`, `WaterReflectance`, `WaterWaveSize`, `WaterWaveSpeed` | Built | A surface that swells, ripples that play in place, the sky and the banks mirrored, what lies under it bent, the sun's glints, and the same seen from below, [set against Studio over many frames](../terrain-place.md#the-water). The shore is a hard edge with no foam, as in Studio; [other light is not compared](../design/to-verify.md) |

## Client and server

| Feature | Status | Note |
|---|---|---|
| Terrain reaching a client | Built | A client that joins gets the grid as it is then, writes among it |
| Terrain in the browser client | Built | The same code as the native client's. `scripts/check-web.sh` draws the terrain place in a headless browser, with its grass, water and snow |
| Changes to terrain reaching a client | Built | Only the chunks that changed cross, at most 32 KiB a turn and the rest in the turns after: 664 bytes for one voxel in the terrain place |
| Streaming terrain by distance: `StreamingEnabled`, `StreamingMinRadius`, `StreamingTargetRadius`, `StreamOutBehavior`, `Player.ReplicationFocus` | Built | A client is sent the chunks within the target radius of its focus, nearest first, and under `Opportunistic` drops those it leaves behind. How Studio pieces and orders terrain is [not compared](../design/to-verify.md) |
| `Player:RequestStreamAroundAsync` | Built | Waits until the terrain round the point has come; it stays 5 seconds |
| `AddReplicationFocus`, `StreamingIntegrityMode` | Built | As for [everything that streams](../design/streaming.md) |
| Distant terrain kept visible when it is not streamed in | Built | A client is told a few bytes of each chunk out of its range, [from which it draws it](../design/client-and-server.md#terrain-out-of-range) as it draws far terrain: in voxels 8 times as wide, with nothing to collide with. How Studio's looks is [not compared](../design/to-verify.md) |

## Properties of Terrain

Every property can be read and set from a script unless the note says otherwise, and reaches a client as any property does. The status says whether it does what it does in Studio.

| Property | Status | Note |
|---|---|---|
| `WaterColor` | Built | The colour of the water itself, however deep |
| `WaterTransparency` | Built | 1 is clear and 0 opaque; how much of what is behind shows, however deep the water, as in Studio |
| `WaterReflectance` | Built | 1 mirrors the sky most and 0 not at all |
| `WaterWaveSize` | Built | 0 to 1. Sets how high and how long the swell is, as in Studio; the ripples do not depend on it. Rays and floating parts meet a flat surface, as in Studio |
| `WaterWaveSpeed` | Built | How many studs a second the swell runs, and how fast the ripples play; 0 is still |
| `MaterialColors` | Built | Read from the place and tints each material. Not scriptable, as in Studio |
| `Decoration` | Built | Turns grass blades on and off, at run time too |
| `GrassLength` | Built | 0.1 to 1; sets the height of the blades |
| `MaxExtents` | Built | Read only; -32000 to 32000 |
| `SmoothGrid` | Built | The voxels a place stores; hidden |
| `Materials` | Built | The material slots a place stores; hidden. Read and written byte for byte as Studio stores them |
| `PhysicsGrid` | Built | Hidden. [Kept, of no effect](#the-voxels) |
| `IsSmooth` | Built | Deprecated. Always true, read only |
| `Workspace.GlobalWind` on grass | Built | Leans the blades further as the wind grows and sends ripples downwind, set against Studio at several wind speeds; in still air the blades sway gently |

## Materials

| Feature | Status | Note |
|---|---|---|
| The 21 solid materials and water | Built | Each solid one with our own image |
| Density, friction and elasticity by material | Built | From the table parts use, or an override's `CustomPhysicalProperties`. A slot of a place's own keeps its base's, whatever its variant says, as the public page has it |
| A colour for each material: `MaterialColors`, `GetMaterialColor`, `SetMaterialColor` | Built | The colours tint the images, and a script reads and sets them |
| Material slots: `SetMaterialSlot`, `GetMaterialSlot`, `ResetMaterialSlot` | Built | 64 slots: air, water, the 21 defaults, and 41 free for custom materials, with Studio's errors. A custom slot collides and reads in a ray cast as the material it is made from. Setting a default's slot is not compared with Studio |
| Painting a slot: the `SolidMaterialIndex` channel | Built | |
| A freed slot drawn bright purple | Built | |
| `MaterialService` overrides of a base material: `SetBaseMaterialOverride`, `GetBaseMaterialOverride`, `GetMaterialVariant`, the `…Name` properties | Built | An override gives terrain of that material the variant's images and its physical properties |
| `MaterialVariant`: `BaseMaterial`, `ColorMap`, `NormalMap`, `RoughnessMap`, `MetalnessMap`, `StudsPerTile`, `MaterialPattern`, `CustomPhysicalProperties`, `EmissiveStrength`, `EmissiveTint`, the emissive mask | Built | For a slot that names the variant and for an override. Images of any size. With no `ColorMap` the ground is its slot's colour under the other maps. `AlphaMode` is of no effect on terrain, as the alpha of its `ColorMap` is not used there. The physical properties are an override's alone |
| `TerrainDetail`: other images for the top, side and bottom faces, by `Face` | Built | Every map, `StudsPerTile`, `MaterialPattern` and the emissive properties of its own. Of several for one face the first counts |
| `MaterialService.Use2022Materials` | Built | Of no effect, on terrain and on parts. It picks between Studio's older images and its newer; no script may read or set it, and our one set of images stands for the newer |
| Grass blades on grass, moved by the wind | Built | On the Grass material only, in tufts out to 360 studs, thinning with distance, with size, density and motion set against Studio. None on slopes over 45 degrees, and a character does not push them aside, as in Studio. Blades cast no shadow |

## The script API

| Method | Status | Note |
|---|---|---|
| `Workspace.Terrain` | Built | |
| `FillBall`, `FillBlock`, `FillCylinder`, `FillRegion` | Built | Each voxel gets the amount Studio gives it, and solid, water and air meet as they do there |
| `FillWedge` | Built | Upright, turned, thin and between voxels, each voxel as Studio fills it |
| `ReplaceMaterial` | Built | Keeps each voxel's amount |
| `Clear` | Built | |
| `ReadVoxels`, `WriteVoxels` | Built | Studio's region rules, limit of 4,194,304 voxels and error messages |
| `ReadVoxelChannels`, `WriteVoxelChannels` | Built | Channels `SolidMaterial`, `SolidMaterialIndex`, `SolidOccupancy` and `LiquidOccupancy` |
| `Region3`, `Region3int16`, `Vector3int16`, `Region3:ExpandToGrid` | Built | |
| `WorldToCell`, `CellCenterToWorld`, `CellCornerToWorld` | Built | |
| `WorldToCellPreferSolid`, `WorldToCellPreferEmpty` | Built | Water and any amount of a solid count as solid, and of neighbours equally near the first along X, then Y, then Z is given, as in Studio |
| `CountCells` | Built | Counts every voxel that holds anything, water too. Studio's count is a little off for blocks of odd size: 2 for one voxel alone, and 29,680 for 29,791 |
| `GetMaterialColor`, `SetMaterialColor` | Built | Read and write `MaterialColors`, with Studio's errors and Studio's colours for a terrain made new |
| `SetMaterialSlot`, `GetMaterialSlot`, `ResetMaterialSlot` | Built | A slot loses its variant's name when the variant goes |
| `MaterialService:GetBaseMaterialOverride`, `SetBaseMaterialOverride`, `GetMaterialVariant` | Built | |
| `CopyRegion`, `PasteRegion`, `TerrainRegion.SizeInCells`, `IsSmooth` | Built | A copy costs by what it holds, so all of `MaxExtents` can be copied |
| `RaycastParams.IgnoreWater` | Built | |
| `GetCell`, `SetCell`, `SetCells`, `GetWaterCell`, `SetWaterCell`, `AutowedgeCell`, `AutowedgeCells` | Built | Deprecated, from the terrain before voxels with occupancy; each reads and writes [the voxels there are now](../design/terrain.md#cells-and-copies) as Studio does |
| `ConvertToSmooth` | Refused | Deprecated, and for plugins alone |

## Not from a script

| Feature | Status | Note |
|---|---|---|
| Importing a heightmap or colormap, generating biomes, sea level, the brushes | Not built | Studio's editor does these, not a running game; a place brings their result as voxels |

## Voxels a block at a time

`TerrainReadOperation`, `TerrainWriteOperation`, `TerrainModifyOperation` and `TerrainIterateOperation`, and the methods that give them, `ReadVoxelsAsync_beta` and its kin, are not built: they are on no public page.
