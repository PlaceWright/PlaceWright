# The assets place

`fixtures/places/13-assets/Assets.rbxlx` is the Baseplate with an asset of every type and every way to name one, for work on [assets](features/assets.md). `placewright.toml` beside it makes the folder a project, and `assets/` holds its files, all our own: the images, the tones, the cube and the font were made for it. No asset with one of its ids exists, so in Studio the place shows none of them.

The images each say what type of file they are.

## In the world

| Station, at Z -24 | Shows |
|---|---|
| `Png`, `Jpeg`, `Bmp`, `Tga`, `Gif`, `Webp` | A decal of each type. The TGA and the WebP are discs, clear round them. The GIF moves, and its first picture says `GIF`; a second would say `TWO` |

| Station, at Z -44 | Shows |
|---|---|
| `DecalModel` | A decal by the id of a decal's model file: the picture that says `PNG` |
| `Shipped` | `rbxasset://textures/placewright/Star.png`: a yellow star |
| `Named` | `rbxgameasset://Images/Our Star`: a green star |
| `Surface` | A `MeshPart` whose `SurfaceAppearance` has the BMP as its colour |
| `Sprites` | A `ParticleEmitter` of the TGA |
| `Textured` | A `SpecialMesh` with the WebP |

## On the screen

- Two labels in our own font family, the second in its bold face, a font file of its own.
- Four thumbnails: a pass (a pink star), an asset (the GIF), a person (our figure), and the WebP by its id.
- Three buttons that play a tone each from a FLAC, an Ogg and an MP3 file, from low to high.

`ServerScriptService.LoadCrate` loads a model by its id: a crate with a decal and a script that turns it, at (0, 3, -10). Until [a script can load one](design/game-models.md#not-built) it warns instead.

`crates/packager/tests/supplied.rs` checks that every asset of the place reaches its packs.
