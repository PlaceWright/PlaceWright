# Custom meshes

Part of the [headless core design](../core-design.md): reading mesh files, and drawing the parts that show them. The rest of the renderer is in [rendering.md](rendering.md). [The meshes place](../meshes-place.md) is the fixture for it.

## Reading a mesh file

`placewright_mesh::read(bytes)` gives a `Mesh`: vertices with a position, a normal, image coordinates and a colour; triangles; and, for a mesh that bends, its bones and up to four of them for each vertex. It is at full detail: the triangles of the lesser levels of detail are left out.

The bytes are read as the [public community write-up](https://devforum.roblox.com/t/roblox-filemesh-format-specification/326114) describes them and as the files themselves show, and the compressed part of version 7 as the public [Draco specification](https://google.github.io/draco/spec/) does.

| Version | Laid out as | Tested on |
|---|---|---|
| 1.00, 1.01 | Text, a corner at a time | Files written by hand |
| 2.00 | A header, vertices of 36 or 40 bytes, triangles | Real files |
| 3.00, 3.01 | As 2, with levels of detail | Files written by hand |
| 4.00, 4.01, 5.00 | As 3, with a skeleton. What moves a face in 5 is not read | Real files of 4.01 |
| 6.00 | Named chunks, one after another; one not known is passed over | Files written by hand |
| 7.00 | As 6, the mesh compressed with Draco: triangles in order, attributes plain, as whole numbers or quantized | Real files |

Any other version, and Draco's EdgeBreaker, metadata and octahedral normals, are refused by name. Every count is held to the bytes left or to the most a mesh may have (4 million vertices or triangles, 8 Draco attributes) before anything is made for it, and a damaged file is an error and never a panic.

`Mesh::posed(&Pose)` moves the vertices to where the bones are now. A bone the pose does not name keeps its place on its parent.

## From the tree

`placewright-scene` gives a block a `Model` in these cases:

- **A `MeshPart` with `MeshContent`**: `Fit::Fill`, the mesh stretched so its box is the part's `Size`. The `Bone`s in the part, by name, are its pose: each `CFrame` on what holds it, moved by its `Transform`. `DoubleSided` shows the backs of faces.
- **A `SpecialMesh` of type `FileMesh` with `MeshContent`**: `Fit::Times`, at its own size times `Scale`, moved by `Offset`, whatever the part's `Size`. Its image is multiplied by `VertexColor`.

What is over it is a `Skin`. A `SurfaceAppearance` in the part gives it, with its colour, normal, roughness and metalness images, `AlphaMode` and `Color`; without one, the part's `TextureContent` does, laid over the part's colour. A mesh with neither is drawn in the part's colour and material.

## Loading

The `ImageFeed` asks for each mesh and image as a picture first names it, and has it read and decoded on the host's `Runner` where there is one, half the machine's threads at most, so the window's thread does not wait. A browser decodes on the page's thread, under its budget, so a place of many large images takes far longer there: the meshes place about 15 seconds, where the native player takes 3. An image wanted as two things is fetched once.

- A part is not drawn until its mesh has come, nor, where an image cuts it out, until that has. **Proposed.**
- A mesh that cannot be had is warned of once and its part drawn as its box. **Proposed.** An image that cannot be had is left out.
- Images over meshes are held at 1024 pixels a side at most, roughness and metalness at 512. **Proposed.**
- The smaller copies of an image that cuts out keep the share of it that shows, so leaves do not thin out with distance.

## Drawing

- `ModelPainter` keeps one vertex and index buffer for each mesh and one copy of each image, whatever the number of parts that show them. Parts alike are drawn as instances in one call. A bent mesh is made once for each pose, on the processor, and kept 120 frames after it was last drawn. A `Bone` an animation moves changes the pose every frame, so many animated creatures at once cost the processor that work each frame and keep 120 poses each.
- A part outside the view is not drawn, nor into a shadow map it cannot cast into.
- A pipeline is made when a frame first wants it, through the [runner](rendering.md#the-renderers-start).
- A mesh is shaded by the same source as a block (`shade.wgsl`), so the two look alike in one light, haze and shadow.
- **Alpha.** `Overlay` lays the image over the part's colour. `Transparency` cuts a solid part out where the image's alpha is under a half, its edge smoothed over the picture's samples, and casts a shadow of the same outline; a part with a `Transparency` of its own is blended. `TintMask` says how much of `Color` the image takes. Cutting a solid part out rather than blending it is **Proposed**: it needs no order between leaves.
- **Normal.** The way images run across the surface is worked out from the image coordinates, not read from the file, whose stored tangents are not always along the image.
- **Metal** mirrors the sky's light, sharply where smooth, and blurred into the light round it as it gets rougher.

A mesh is also what its part [collides as](physics.md#meshes).

## Not drawn

- Lesser levels of detail: a mesh is drawn in full however far away it is, which an integrated adapter feels.
- `Decal`s and `Texture`s on a custom mesh.
- `Reflectance`, and a material's pattern where an image covers it.
- What is see-through and overlaps itself is drawn in the file's order.
