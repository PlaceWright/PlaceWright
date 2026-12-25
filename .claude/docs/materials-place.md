# The materials place

`fixtures/places/14-materials/Materials.rbxlx` is the Baseplate with a `MaterialVariant` of each kind on terrain and on parts, for work on [materials](features/parts.md#materialvariant-and-materialservice) and [terrain](features/terrain.md#materials). `placewright.toml` beside it makes the folder a project, and `assets/` holds its 17 images, all our own, 128 pixels square. No asset with one of their ids exists, so Studio shows the place's materials only once the images are uploaded and the ids changed.

The baseplate is 300 by 200 studs. Each station is 28 studs from the next along X, the first at X -104. It has a mound of terrain at Z -34, a ball of the same terrain in the air over it, whose underside can be seen, and a part 6 studs a side at Z -10 with the same variant.

| Station | X | Base | Shows |
|---|---|---|---|
| `Tiles` | -104 | Ground | `Regular`, with relief and roughness: blue and cream tiles, the grout between them sunk and dull |
| `Pebbles` | -76 | Ground | `Organic`, with relief: grey stones, a red one among them, in no repeating order |
| `Plates` | -48 | Ground | Every map but glow: riveted plates of metal that mirror the sky, and a painted red stripe that does not |
| `Embers` | -20 | Ground | An emissive mask, `EmissiveStrength` 6, `EmissiveTint` orange: cracks that light up, plainest at night |
| `Faces` | 8 | Ground | A `TerrainDetail` for the top and one for the bottom: a white cross on gold above, arrows that point up on green at the sides, rings on purple below. The part has the arrows all round |
| `Bare` | 36 | Ground | A normal map and no `ColorMap`: waves in the slot's own green, and in white on the part |
| `Rink` | 64 | Sand | Overrides `Sand` in `MaterialService`: pale ice with a friction of 0, so what is put on it slides |
| `Meadow` | 92 | Grass | Overrides `Grass`: a mottled green, with blades of grass on top |

The first six are the terrain's own slots 23 to 28; the last two are the default slots of sand and grass. Terrain and part should look alike at each station, but at `Faces` and `Bare`.

`crates/scene/tests/all/terrain.rs` reads the place and checks each station's images.
