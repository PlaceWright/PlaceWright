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
| `SkateboardPlatform`: `ApplySpecificImpulse`, `MoveStateChanged` | Not built | Deprecated |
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
| `CustomPhysicalProperties` | Built | A part takes its own, else its variant's, else those of its material's override, else the material's. See [physics](physics.md) |
| `MaterialService`: `GetBaseMaterialOverride`, `SetBaseMaterialOverride`, `GetMaterialVariant`, and the overrides a place states | Built | |
| `MaterialService.Use2022Materials` | Built | Of no effect: no script may read or set it, and the materials are ours either way |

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
| `RenderFidelity` | Built | `Automatic` draws the middle one of the levels of detail its file holds from 250 studs, and the least from 500; `Precise` the full one always; `Performance` one step lower than `Automatic` (**Proposed**). A mesh of one level is drawn in full |
| `MeshSize` | Built | Of a mesh made by a script, and of one whose place states it |
| `ApplyMesh` | Built | Mesh, image and fidelities. `Size` stays |
| `FluidFidelity` | Built | In [physics](physics.md#part-properties) |
| `CollisionFidelity` | Built | In [physics](physics.md). Where a file does not state it, it is [told by the shape saved](../design/place-loading.md#place-loading) |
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
| `RenderFidelity` | Built | As of a `MeshPart`. A union has one level of detail, so it is always drawn in full |
| `SubstituteGeometry` | Built | The shape and the `Size` of another union |

A union stays its box, and the packager and the hosts say which and why, when its parts are not in the place or the project's assets, when one of its parts is a mesh the game does not have, or when what they make is not the size the place states.

## Solid modelling

What scripts make of parts as the game runs, as [the design](../design/solid-modelling.md) says. What a server makes reaches every client, one that joins later too.

| Member | Status | Note |
|---|---|---|
| `BasePart:UnionAsync`, `SubtractAsync`, `IntersectAsync` | Built | With `CollisionFidelity` and `RenderFidelity`. An operation that would leave nothing raises an error |
| `GeometryService:UnionAsync`, `SubtractAsync`, `IntersectAsync` | Built | Each option: `CollisionFidelity`, `RenderFidelity`, `FluidFidelity`, `SplitApart`, `UseOffCenterCoordinates`. One that would leave nothing gives an empty array |
| `GeometryService:BakeToMeshAsync` | Not built | |
| `SplitApartAsync`, `SweepPartAsync`, `FragmentAsync`, `GenerateFragmentSites` | Built | |
| `CalculateConstraintsToPreserve` | Built | Each option |

What goes in is blocks, balls, cylinders, wedges, corner wedges, unions and `MeshPart`s with closed meshes. A mesh that is not closed raises an error.

## `EditableMesh`

| Member | Status | Note |
|---|---|---|
| `AssetService:CreateEditableMesh`, `CreateEditableMeshAsync` | Built | Of a mesh of the game's pack, of content the game made, or of another `EditableMesh`; `FixedSize` |
| `AssetService:CreateMeshPartAsync` | Built | Of a mesh of the pack, or of an `EditableMesh` by `Content.fromObject` |
| `AssetService:CreateDataModelContentAsync` | Built | Of an `EditableMesh` or an [`EditableImage`](#editableimage) |
| Vertices, faces, normals, UVs and colours: `Add…`, `Get…`, `Set…`, `Remove…`, `ResetNormal`, `Triangulate`, `MergeVertices`, `Clear` | Built | Parts that show the mesh are drawn as it changes |
| `Batch…` | Built | |
| `RaycastLocal`, `FindClosestPointOnSurface`, `FindClosestVertex`, `FindVerticesWithinSphere` | Built | |
| Bones and their weights | Built | A virtual bone is kept as such, and only one can be in a pose of a face |
| `GetFacsPose`, `SetFacsPose`, `SetFacsBonePose`, `GetFacsPoses`, `GetFacsCorrectivePose`, `SetFacsCorrectivePose`, `GetFacsCorrectivePoses` | Built | A `MeshPart` made of the mesh moves with the `FaceControls` in it. A mesh from a file has no poses, as those in the file are [not read](../design/meshes.md#faces) |
| `Destroy` | Built | A part that shows the mesh is drawn no more, and still collides as it did |

An `EditableMesh` stays on the side that made it, as on Roblox: a part made of one on a server has no mesh on the clients. `CreateDataModelContentAsync` makes content that crosses.

## `EditableImage`

| Member | Status | Note |
|---|---|---|
| `AssetService:CreateEditableImage` | Built | `Size`, from 1 to 1024 pixels each way; 512 by 512 if none is given |
| `AssetService:CreateEditableImageAsync` | Partial | Of an image of the game's pack, of content the game made, or of another `EditableImage`. A pack's image is not on a [separate server](../design/known-gaps.md), and `rbxthumb://` is not taken |
| `Size` | Built | Read-only |
| `ReadPixelsBuffer`, `WritePixelsBuffer` | Built | |
| `DrawCircle`, `DrawLine`, `DrawRectangle` | Built | Each `ImageCombineType`, `ImageAlphaType` and `AntiAliasing` |
| `DrawImage`, `DrawImageTransformed` | Built | `CombineType`, `AlphaBlendType`, `SamplingMode`, `PivotPoint` |
| `DrawImageProjected`, `SampleImageProjected` | Built | Of an `EditableMesh`, or of a `WrapTextureTransfer` that was [prepared](characters.md#layered-clothing) |
| `Destroy` | Built | What shows the image shows none |
| `ReadPixels`, `WritePixels` | Not built | On no public page |

`Content.fromObject(image)` can be set wherever content of an image is: `ImageLabel` and `ImageButton`, `Decal`, `Texture`, `MeshPart.TextureContent`, `SurfaceAppearance`, `Beam` and the rest. A change shows in the next frame. An `EditableImage` stays on the side that made it, as on Roblox; one kept by `CreateDataModelContentAsync` crosses.

| What takes images | Status | Note |
|---|---|---|
| `AssetService:CreateSurfaceAppearanceAsync`, `CreateDecalAsync` | Built | |
| `AssetService:ComposeDecalAsync`, `GetComposedDecalLayers` | Built | The maps of a composed decal read as `Opaque` content |
| `AssetService:PromptCreateAssetAsync`, `PromptCreatePlatformContentAsync`, `CreateAssetAsync`, `CreateAssetVersionAsync` | Platform only | Each gives `UploadFailed` and no asset, and warns |
| `AssetService:CreatePlatformContentAsync` | Platform only | Raises an error, as it does for every failure |
| `AssetService:CreateTextureAsync` | Not built | On no public page |

## Adornments

Shown under `Workspace`, a `PlayerGui` or the `CoreGui`, on the `Adornee`, unless an adornment it is inside has `Visible` off. In a `PlayerGui` or the `CoreGui` the pointer can take hold of handles, with the mouse or a finger, as [the design](../design/rendering.md#handles-under-the-pointer) says; no public page gives the other adornments an event.

| Class | Status | Note |
|---|---|---|
| `SelectionBox` | Built | `Color3`, `LineThickness`, `Transparency`, `SurfaceColor3`, `SurfaceTransparency`, `Visible` |
| `SelectionSphere` | Built | The same |
| `SurfaceSelection` | Built | `TargetSurface` |
| `Handles` | Built | `Style`, `Faces`; `MouseButton1Down`, `MouseButton1Up`, `MouseDrag`, `MouseEnter`, `MouseLeave`, each with the face |
| `ArcHandles` | Built | `Axes`; the same events, each with the axis |
| `BoxHandleAdornment`, `SphereHandleAdornment`, `ConeHandleAdornment`, `CylinderHandleAdornment`, `PyramidHandleAdornment`, `LineHandleAdornment`, `ImageHandleAdornment` | Built | Every size, `CFrame`, `SizeRelativeOffset`, `AlwaysOnTop`, `ZIndex`, `DoubleSided`, `AdornCullingMode` and `Shading`; `MouseButton1Down`, `MouseButton1Up`, `MouseEnter`, `MouseLeave` |
| `WireframeHandleAdornment` | Built | `AddLine`, `AddLines`, `AddPath`, `AddText`, `Clear`, `Thickness`, `Scale`. What is added is shown on the side that added it. The events of a handle adornment |
| `SelectionPartLasso`, `SelectionPointLasso` | Built | Deprecated. A line of 3 pixels from the `Humanoid`'s torso to the `Part` or the `Point`; `Transparency` does nothing, as documented |
| `FloorWire` | Not built | Deprecated, and its page does not say which way it goes |

## `Highlight`

How it is drawn is in [highlight](../design/highlight.md).

| Member | State |
|---|---|
| `Adornee`, or else its parent; `Enabled` | Built |
| `FillColor`, `FillTransparency`, `OutlineColor`, `OutlineTransparency` | Built |
| `DepthMode` | Built |

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `FormFactorPart`, `TriangleMeshPart`, `DataModelMesh`, `BevelMesh`, `FaceInstance` | Built | What parts, their meshes and their images are, for `IsA` |
| `GuiBase3d`, `InstanceAdornment`, `PVAdornment`, `PartAdornment`, `HandleAdornment`, `HandlesBase`, `SelectionLasso` | Built | What the adornments are |
| `Hole`, `MotorFeature` | Not built | Of parts long before terrain. Kept, and do nothing |
| `Dragger`, `AdvancedDragger` | Not built | Move parts by hand in tools for building. A [`DragDetector`](interaction.md#dragdetector) does it in a game |
| `MeshPart:GetSurfaceSlotsAsync` | Not built | On no public page |
