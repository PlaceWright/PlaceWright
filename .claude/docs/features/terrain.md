# Terrain

The detail of the Terrain row of the [feature list](index.md). How it is built is in [the terrain design](../design/terrain.md); how near it is to Studio is in [the terrain place](../terrain-place.md).

Each line is Built, Partial or Not built, as in the feature list.

## The voxels

| Feature | Status | Note |
|---|---|---|
| Reading `Terrain.SmoothGrid` from a place | Built | Matches what Studio reads from the terrain place exactly |
| Solid materials, grass to pavement | Built | |
| Occupancy | Built | In 255ths, as `ReadVoxelChannels` gives |
| Water, and water with solid in one voxel | Built | |
| `Terrain.PhysicsGrid` | Not built | Not read; collision comes from the voxels |
| Writing a grid back to bytes | Not built | |

## The surface

| Feature | Status | Note |
|---|---|---|
| The mesh of the ground | Built | Within a stud of Studio's ray casts on the terrain place, 0.06 studs off on average |
| Brick and wood planks as cubes | Built | |
| Rough materials: slate, rock, basalt, cracked lava, cobblestone, ice | Partial | Meshed as even materials, up to 0.6 studs from Studio's |
| Concrete and pavement | Partial | Meshed as even materials; Studio flattens them |
| The mesh of water | Built | |
| Less detail far away | Not built | Every chunk is meshed in full |

## Collision

| Feature | Status | Note |
|---|---|---|
| Parts on terrain | Built | Loose parts land, rest and slide on it |
| Characters on terrain | Built | They stand, walk up hills and are held back by `MaxSlopeAngle` |
| `Workspace:Raycast` against terrain | Built | Gives the `Terrain` and the material of the voxel hit; matches Studio's record of the terrain place within a stud |
| Friction and elasticity by material | Built | From the same table parts use |
| `Humanoid.FloorMaterial` on terrain | Built | Read under the middle of the character, not at the point it touches |
| Rays and water: `RaycastParams.IgnoreWater` | Not built | A ray always passes through water |
| Swimming, and water pushing parts | Not built | Water collides with nothing |
| Rebuilding only the chunks that changed | Not built | Any change to the grid builds the whole body again |

## Drawing

| Feature | Status | Note |
|---|---|---|
| The ground, with a texture for each material | Not built | |
| Blending where materials meet | Not built | |
| `MaterialColors` | Not built | |
| Shadows on and from terrain | Not built | |
| Water: `WaterColor`, `WaterTransparency`, `WaterReflectance`, `WaterWaveSize`, `WaterWaveSpeed` | Not built | |
| Grass blades: `Decoration`, `GrassLength` | Not built | |
| Custom terrain materials: `MaterialVariant`, `MaterialService` | Not built | |

## Client and server

| Feature | Status | Note |
|---|---|---|
| Terrain reaching a client | Not built | |
| Terrain in the browser client | Not built | |
| Changes to terrain reaching a client | Not built | |
| Streaming terrain by distance | Not built | |

## The script API

| Feature | Status |
|---|---|
| `ReadVoxels`, `WriteVoxels`, `ReadVoxelChannels`, `WriteVoxelChannels` | Not built |
| `FillBlock`, `FillBall`, `FillCylinder`, `FillWedge`, `FillRegion`, `ReplaceMaterial`, `Clear` | Not built |
| `WorldToCell`, `CellCenterToWorld`, `CellCornerToWorld`, `MaxExtents` | Not built |
| `CopyRegion`, `PasteRegion`, `TerrainRegion` | Not built |
| `GetMaterialColor`, `SetMaterialColor` | Not built |
| `Workspace.Terrain` | Built |
