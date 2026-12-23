# Parts

The detail of the parts and unions rows of the [feature list](index.md): how every kind of part looks, what lies over it, and the adornments that mark it. What parts collide as is in [physics](physics.md), mesh files are in [the meshes design](../design/meshes.md), and how the rest is drawn is in [the rendering design](../design/rendering.md).

Each line is Built, Partial or Not built, as in the feature list. Every property is read again as it changes, whichever side changes it, on the desktop and in a browser. No picture here has been compared with Studio but where the design says so; what is a guess is in [to verify](../design/to-verify.md).

## Kinds of part

| Class | Status | Note |
|---|---|---|
| `Part` | Built | Each `Shape`: `Block`, `Ball`, `Cylinder`, `Wedge`, `CornerWedge` |
| `WedgePart`, `CornerWedgePart` | Built | |
| `TrussPart` | Built | Four posts with rungs, and between them what `Style` asks: `AlternatingSupports`, `BridgeStyleSupports`, `NoSupports`. **Proposed:** how thick each is. A decal on one is not shown |
| `MeshPart` | Built | See [below](#meshpart) |
| `SpawnLocation`, `Seat`, `VehicleSeat`, `SkateboardPlatform`, `FlagStand` | Built | Blocks, with what their decals show |
| `UnionOperation`, `IntersectOperation`, `NegateOperation`, `PartOperation` | Built | See [below](#unions) |
| `Terrain` | | In [terrain](terrain.md) |

## `BasePart`

| Property | Status | Note |
|---|---|---|
| `Size`, `CFrame` and the rest of a part's place | Built | |
| `Color`, `BrickColor`, `brickColor` | Built | |
| `Material` | Built | Each with a pattern of our own, not Studio's images |
| `MaterialVariant` | Built | A `MaterialVariant` in `MaterialService` of that name and of the part's `Material` |
| `Transparency`, `LocalTransparencyModifier` | Built | |
| `Reflectance` | Built | Mirrors the sky, as Roblox does, and nothing else |
| `CastShadow` | Built | A see-through part casts none |
| `TopSurface` and the other five | Built | As Roblox shows them today: on `Plastic` alone. `Studs`, `Inlet`, `Universal`, and `Glue` and `Weld` as grooves; `Hinge`, `Motor` and `SteppingMotor` show a pin on any material; `SmoothNoOutlines` is smooth |
| `TopParamA`, `TopParamB`, `TopSurfaceInput` and their like | | In [physics](physics.md): they turn a motor and show nothing |

### Materials with a look of their own

| Material | Look |
|---|---|
| `Neon` | Shines in its own colour, takes no light or shadow, and glows with a `BloomEffect` |
| `ForceField` | Faint seen square on and strong at a glance, over the texture of a mesh too: the lighter the image, the more shows |
| `Glass` | Smooth, mirrors the sky, and its edge is clearer than its middle. It does not bend what is behind it, and does not hide see-through things behind it, which Roblox's does |
| `Air`, `Water` | A part cannot have them |

## `MaterialVariant` and `MaterialService`

| Member | Status | Note |
|---|---|---|
| `BaseMaterial`, `StudsPerTile` | Built | |
| `ColorMap`, `NormalMap`, `RoughnessMap`, `MetalnessMap` and the `Content` spelling of each | Built | |
| `EmissiveMaskContent`, `EmissiveStrength`, `EmissiveTint` | Built | |
| `MaterialPattern` | Built | `Organic` mixes copies of the image turned aside, so no repeat shows |
| `AlphaMode`, `Color` | Built | |
| `CustomPhysicalProperties` | | In [physics](physics.md) |
| `MaterialService`: `GetBaseMaterialOverride`, `SetBaseMaterialOverride`, `GetMaterialVariant`, and the overrides a place states | Built | |
| `MaterialService.Use2022Materials` | | Of no effect: the materials are ours either way |

## `Decal` and `Texture`

On any face of any shape, on a `MeshPart`, a `SpecialMesh` and a union.

| Property | Status | Note |
|---|---|---|
| `Face` | Built | On a round, a slope or a mesh, all that is turned towards that face |
| `Texture`, `TextureContent`, `ColorMap`, `ColorMapContent` | Built | |
| `Color3`, `Transparency`, `LocalTransparencyModifier` | Built | |
| `ZIndex` | Built | The higher over the lower, of any class |
| `Rotation`, `UVOffset`, `UVScale` | Built | |
| `NormalMapContent`, `RoughnessMapContent`, `MetalnessMapContent`, `EmissiveMaskContent`, `EmissiveStrength`, `EmissiveTint` | Built | |
| `ResampleMode` | Built | |
| `StudsPerTileU`, `StudsPerTileV`, `OffsetStudsU`, `OffsetStudsV` | Built | Of a `Texture` |

## `MeshPart`

| Property | Status | Note |
|---|---|---|
| `MeshId`, `MeshContent` | Built | |
| `TextureID`, `TextureContent` | Built | |
| `DoubleSided` | Built | |
| `RenderFidelity` | Partial | Read by nothing: a mesh is drawn at full detail at any distance, as `Precise` is |
| `CollisionFidelity` | Built | In [physics](physics.md) |
| `Bone`s in it | Built | They bend the mesh on the graphics device, by `CFrame` and `Transform` |

## `SurfaceAppearance`

| Property | Status | Note |
|---|---|---|
| `ColorMap`, `NormalMap`, `RoughnessMap`, `MetalnessMap` and the `Content` spelling of each | Built | |
| `AlphaMode` | Built | `Overlay`, `Transparency`, `TintMask`, `Opaque` |
| `Color` | Built | |
| `EmissiveMaskContent`, `EmissiveStrength`, `EmissiveTint` | Built | |
| `ResampleMode` | Built | |
| `SurfaceSlot` | Not built | In the reflection data and on no public page |

## The older meshes in a part

| Member | Status | Note |
|---|---|---|
| `SpecialMesh.MeshType` | Built | Every item: `Head`, `Torso`, `Wedge`, `Sphere`, `Cylinder`, `FileMesh`, `Brick`, `Prism`, `Pyramid`, `ParallelRamp`, `RightAngleRamp`, `CornerWedge`. **Proposed:** the shapes of the four ramps, which no page describes |
| `SpecialMesh.MeshId`, `TextureId` | Built | |
| `Scale`, `Offset`, `VertexColor` | Built | |
| `BlockMesh`, `CylinderMesh` | Built | A `CylinderMesh` stands upright |

## Unions

A union is made again from the parts it was made of, which its place file or its asset keeps, as [the design](../design/meshes.md#unions) says. **Proposed.** No file of a real union has been tried.

| Member | Status | Note |
|---|---|---|
| The solid of a `UnionOperation` | Built | Blocks, balls, cylinders, wedges, corner wedges, other unions and `MeshPart`s, joined and cut |
| `IntersectOperation` | Built | |
| `NegateOperation` | Built | Cuts, in a union. By itself it is its box |
| `UsePartColor` | Built | Else each face has the colour of the part it is from |
| `SmoothingAngle` | Built | |
| `CollisionFidelity` | Built | |
| `TriangleCount` | Built | Of our mesh, so not Studio's number |
| `RenderFidelity` | Partial | Drawn at full detail, as `Precise` is |
| `SubstituteGeometry` | Not built | |
| `BasePart:UnionAsync`, `SubtractAsync`, `IntersectAsync`, and `GeometryService` | Not built | Solid modelling as the game runs: a mesh made then has no way to the players |

A union stays its box, and the packager and the hosts say which and why, when its parts are not in the place or the project's assets, when one of its parts is a mesh the game does not have, or when what they make is not the size the place states.

## Adornments

Shown under `Workspace` or a `PlayerGui`, on the `Adornee`. The input events of `Handles`, `ArcHandles` and the handle adornments are not fired; the rest is what is shown.

| Class | Status | Note |
|---|---|---|
| `SelectionBox` | Built | `Color3`, `LineThickness`, `Transparency`, `SurfaceColor3`, `SurfaceTransparency`, `Visible` |
| `SelectionSphere` | Built | The same |
| `SurfaceSelection` | Built | `TargetSurface` |
| `Handles` | Partial | `Style`, `Faces`. No events |
| `ArcHandles` | Partial | `Axes`. No events |
| `BoxHandleAdornment`, `SphereHandleAdornment`, `ConeHandleAdornment`, `CylinderHandleAdornment`, `PyramidHandleAdornment`, `LineHandleAdornment`, `ImageHandleAdornment` | Partial | Every size, `CFrame`, `SizeRelativeOffset`, `AlwaysOnTop`, `ZIndex`, `DoubleSided`, `AdornCullingMode` and `Shading`. No events |
| `WireframeHandleAdornment` | Built | `AddLine`, `AddLines`, `AddPath`, `AddText`, `Clear`, `Thickness`, `Scale`. What is added is shown on the side that added it |

