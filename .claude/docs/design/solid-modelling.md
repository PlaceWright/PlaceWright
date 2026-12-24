# Solid modelling

Part of the [headless core design](../core-design.md): joining and cutting parts, and meshes that scripts make. How a place's own unions are found and read is in [meshes](meshes.md#unions), and every member scripts have is in [the parts list](../features/parts.md#solid-modelling).

What the operations are to do comes from the [public guide](https://create.roblox.com/docs/parts/solid-modeling) and the reference of [`GeometryService`](https://create.roblox.com/docs/reference/engine/classes/GeometryService), [`BasePart`](https://create.roblox.com/docs/reference/engine/classes/BasePart) and [`EditableMesh`](https://create.roblox.com/docs/reference/engine/classes/EditableMesh). How it is done is our own.

## Solids

`placewright_mesh::Solid` is a solid of flat faces with a colour each: a part's shape, or a closed mesh with its image coordinates. A ball has 32 sides round, as has a cylinder.

- `join` unites, cuts or crosses two solids by trees of planes, a method long published. **Proposed:** our own code and no library, because it runs in a browser as it is, needs nothing more to be licensed, and keeps each face's colour and image coordinates, which the libraries looked at drop.
- Numbers are 64-bit, each solid is first brought to about 16 across, and what is within 0.00001 of a plane there is on it.
- `into_mesh` closes the gaps where a corner of one face lies on the edge of another, so a closed solid gives a closed mesh.
- A solid has at most 60,000 faces; an operation that would make more raises an error. Studio makes a result of over 20,000 triangles simpler instead, which is not built.
- `split` parts the bodies that do not touch, `swept` takes the hulls of a convex solid between frames, and `broken` cuts by which of many points is nearest.

## Operations on parts

`placewright-solid` makes parts of parts: `Work` is one operation, asked for once and `run` until the meshes it needs have come. `placewright-place` uses the same pieces to make a place's unions, and `placewright-script` binds the methods.

- The result takes the place, `Material`, `Anchored` and the rest the guide lists from the first part. A `PartOperation` has the first part's `Color` too and shows each face's own; a `MeshPart` is white with the colours in its mesh, so `Color` tints them.
- **Off the middle.** A result keeps the frame of the first part, so `result.CFrame = part.CFrame` puts it right, though its solid may be to one side of that. Its mesh is then named with where its middle is, as a share of the part's size, and the scene, the hulls, `ExtentsCFrame` and a model's box read it from there (`placewright_core::made::middle_of`). `UseOffCenterCoordinates = false` moves the frame to the middle instead.
- A negated part or union in the parts given is cut out.
- Parts need not be in the tree, and a client may use parts the server made, both of which Roblox is stricter on. **Proposed.**
- `CalculateConstraintsToPreserve` takes 0.1 studs for a `tolerance` that is not given. **Proposed.**

**Yielding.** A method yields its thread and the work is done in the next step, on the thread the game runs on, so a large operation holds up that step. A mesh of the game's pack is fetched first, by the host's `MeshFeed`; where nothing fetches meshes the method raises an error after 5 seconds.

## Meshes the running game makes

`placewright_core::made::Made` is kept with the tree, and holds each mesh file made in it under `placewright://made/<hash>`. The part names it in the property any mesh is named in, so everything downstream treats it as one from the pack:

- **The scene**'s `ImageFeed` reads it from there, and lets go of it when it is dropped.
- **The physics** cuts its hulls the first time a part of it is seen, so the part collides as it from its first step. A mesh without hollows is one hull whatever its fidelity.
- **Replication** sends a client the file once, in a `Made` message before the first change that names it, and one with no bytes when it is dropped.

Once 32 MB have been made, those that nothing names any more are dropped. To a script such content reads as `Opaque`, with no `Uri`.

## `EditableMesh`

`placewright_mesh::EditMesh` is the mesh taken apart: vertices with a place, faces of three or four of them, and normals, colours and image coordinates that corners share. Ids are stable and never given twice. It has at most 60,000 vertices and 20,000 triangles.

- A part made of one names two things in its content: the mesh as it was then, which it collides as and measures `MeshSize` by, and the mesh as it is now, which it shows at the scale it had then. `ApplyMesh` brings the first up to date.
- After a change the mesh is written out again once the running scripts have had their turn, however many changes there were.
- It stays on the side it was made on: such content crosses the network as none.
- The normal of a corner that has none given is that of all the faces that share it, the larger the more.
- What the FACS methods give it moves a [face](meshes.md#faces). `SetFacsPose` with no bones clears a pose, and one that was never set has none. Only a virtual bone can be in one, and a combination takes no left and right unit together. **Proposed.**
- A face of four corners is parted along its shorter diagonal. **Proposed.**
- `RaycastLocal` reaches as far as its direction is long, and meets both sides of a face. **Proposed.**
