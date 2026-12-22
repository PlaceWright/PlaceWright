# The meshes place

`fixtures/places/05-meshes/Meshes.rbxlx` is the Baseplate fixture with models that use custom meshes and custom images, for work on the asset step, on mesh loading and on drawing meshes. `placewright.toml` beside it makes the folder a project, so the place's assets are kept in `assets/` there.

## The place

The models are the owner's own, from another of their games. The file holds what a model file holds: names, sizes, positions and asset ids. It holds no mesh and no image; those stay on the owner's account, and the [asset step](packager.md) fetches them.

The baseplate is 400 studs square. Each group below is a folder in Workspace.

| Folder | Holds |
|---|---|
| `GroundCover` | 400 copies of 18 ground cover models (ferns, flowers, tufts, meadow, pebbles), scattered and turned over a patch 60 by 80 studs west of the spawn. Each is one double-sided `MeshPart` with a `SurfaceAppearance` whose colour image is cut out by its alpha |
| `Tools` | Six `Tool`s, each a `MeshPart` handle |
| `Drops` | Ten small props. The rock pile and the tomato are in an older saved form (`MeshId`, and a `SpecialMesh` on the tomato) and their meshes may not be the owner's, so a download can refuse them |
| `Objects` | Nine pieces of furniture; the forge has a smoke image that is not the owner's |
| `Creatures` | Six animals with skinned meshes: `Bone`s, an `AnimationController` and `Animation`s |
| `Building` | Nine building pieces: walls, a door, a window, stairs, a fence, a pillar |
| `Plants` | Six crops and water plants |
| `Trees` | Five trees at 0.3 of their stored size |

It refers to 330 assets: meshes, the colour, normal, roughness and metalness images of each `SurfaceAppearance`, and animations. Every part is anchored.

## Running it

The assets reach the player through a pack, so the place is built and not played from its file:

```bash
bash scripts/fill-runtimes.sh
cargo run --release -p placewright-cli -- build fixtures/places/05-meshes/placewright.toml
```

Every model is drawn with its mesh and images, by [the mesh code](design/meshes.md). The mesh files are of versions 2.00, 4.01 and 7.00; the forge's `Fire`, `Smoke`, `ParticleEmitter` and `PointLight` are switched off in the place, and its helper parts are invisible. `crates/mesh/tests/fixture.rs` reads every mesh of `assets/` and passes over where the folder is absent.
