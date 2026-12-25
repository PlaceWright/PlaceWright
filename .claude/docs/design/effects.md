# Effects

Part of the [headless core design](../core-design.md): particles, beams, trails, `Fire`, `Smoke`, `Sparkles`, `Explosion`, local lights, post effects and clouds. What is built, property by property, is in [the feature list](../features/effects.md); [the effects place](../effects-place.md) shows them. **Proposed:** all of this file; what the public documentation leaves open is listed in [to verify](to-verify.md).

## Where the work is

| Piece | Holds |
|---|---|
| `core::effects` | `EffectCommand`: an `Emit`, a `Clear` or a `SetTextureOffset`, on its way from a script to what draws |
| `script::playback::effects` | Those methods, and what an `Explosion` does to parts, joints and characters |
| `scene::effects` | `EffectsCache`: every effect in `Workspace`, its settings, and its particles and trail pieces, run from frame to frame. `images` draws our own flame, puff, sparkle and particle in code |
| `scene::lighting::post` | The post effects and `Clouds`, read into a `Post` |
| `render::effects`, `effects.wgsl` | What draws particles and ribbons |
| `render::lighting::local_lights`, `local_lights.wgsl` | What every lit shader is told of the lights, and their shadow maps |
| `render::post`, `post.wgsl`, `clouds.wgsl` | The passes over the finished picture, and the clouds |

Effects run on the client alone, native and browser, by the time each frame takes. Nothing of a particle is in the tree, on a server or on the wire, so `Emit`, `Clear` and `SetTextureOffset` called on a server are sent as [`ToClient::Effect`](client-and-server.md) to every client that has the effect, before the events of that step, and each client does as its own script had asked. A client that joins later hears of none. The list of commands is kept only from the first time a host asks for it.

## Running them

- The host keeps one `EffectsCache` and calls `read(model, camera, passed, asked)` once a frame. A place with no effects costs a comparison of two numbers. The list of effects is made again only when something in the tree has moved, and an effect's settings only when one of its own properties changed.
- A particle is a few numbers in its emitter's own list, which grows to its largest and is used again; no particle has an allocation. Its size, colour and the rest are read off the curves by its age when it is drawn.
- What cannot be seen, being outside the view or past the reach, gives nothing to draw and is run four times a second. A particle's view is tested by a ball round the emitter that holds them all.
- A frame counts for half a second at most, so effects go on from where they were after a stop.
- `Fire`, `Smoke`, `Sparkles` and `Explosion` are made of the same emitters, with settings worked out from their few properties in `read.rs`.
- A trail lays a piece each time its attachments have moved `MinLength`; a beam is cut into `Segments` straight pieces along a cubic curve.

## Drawing particles and ribbons

- Every particle is one instance of a square, and every piece of a beam or trail one of a strip. An emitter, beam or trail is one batch, its particles sorted farthest first; batches are drawn among the see-through blocks by how far their middles are. They write no depth.
- One blend serves all: the colour goes out multiplied by how much it covers, and `LightEmission` lowers only the covering, so 0 covers, 1 adds and what is between does both.
- A particle is twice its `Size` across, as measured in Studio. `Squash` multiplies one side and divides the other by 1 plus its size, and `Rotation` turns it counterclockwise.
- With `VelocityParallel` the picture's right lies along the way the particle goes and its face is turned to the eye as far as that allows; with `VelocityPerpendicular` it lies flat across that way. A particle that stands still is drawn in neither.
- `LightInfluence` mixes in the light at the particle: sun, sky and local lights, from all sides at once, since a particle faces the eye and not the light.
- `ZOffset` moves only the depth, not the place or the size.
- Haze lies over them as over blocks.

## Local lights

- A frame has up to 64 lights, those nearest the eye. The picture is cut into 32 by 18 tiles, each holding a bit for every light that can reach what it may show, so a pixel works out only those. Blocks, meshes, terrain, grass and effects all call the same function.
- Shadows are maps of 512 texels, one for a spot or surface light and six for a point, up to 24. Those of a point see 94 degrees, not 90, so an edge has something to read on either side. A map is drawn again only when its light, or a block in its reach, changes.
- A surface light is lit from the nearest point of its face, so a long one lights evenly along itself.

## Explosions

An `Explosion` goes off once, on the scheduler step after it enters `Workspace`, on the side that made it: `placewright_simulation::step`, which the client, the game server and `placewright-cli run` each step with, sets it off. It finds the parts whose box is within `BlastRadius`, throws those that are not anchored, breaks the joints of those within `DestroyJointRadiusPercent` of it, sets the `Health` of a character it would so take apart to 0 unless a `ForceField` guards it, fires `Hit` for each part, and leaves the tree after 3 seconds. The look is drawn by each client that has the instance, and is the same size whatever the radius, as the public documentation says.

## Post effects and clouds

- A frame that asks for none is drawn straight into its picture. One that does is drawn into a picture of the painter's own and goes through only the passes it needs: a half-size blurred copy for blur and depth of field, a quarter-size one for bloom and one for the sun's rays, then a last pass that puts them together and corrects the colours. Depth of field and the rays read the depth.
- They work on the picture after the tone curve, 8 bits a channel, as [there is no bright intermediate picture](rendering.md#light-shadow-and-sky). So a bloom's threshold is met by how near white a thing is shown, worked back to a brightness, and everything past white glows alike.
- Every `ColorCorrectionEffect` is a matrix, and several are multiplied into one.
- Words and images in the world are part of the picture and blur with it; the interface on the screen and the pointer are not.
- Clouds are drawn as the last of the sky, by steps through a flat layer of noise. They are not in the water's mirror, and cast no shadow: no public source says Roblox's do.

## What a quality level gives

| Level | Particles | Share of `Rate` | Seen within, studs | Lights | Light shadow maps | Bloom, focus, rays | Cloud steps |
|---|---|---|---|---|---|---|---|
| 8 to 10 | 60,000 | all | 1,000 | 64 | 24 | Yes | 12 |
| 6, 7 | 30,000 | 0.8 | 500 | 32 | 12 | Yes | 8 |
| 5 | 24,000 | 0.7 | 400 | 24 | 6 | Yes | 5 |
| 4 | 16,000 | 0.6 | 320 | 16 | 1 | Yes | 5 |
| 3 | 12,000 | 0.5 | 260 | 16 | 1 | No | 3 |
| 2 | 8,000 | 0.4 | 200 | 8 | None | No | 3 |
| 1 | 6,000 | 0.3 | 150 | 8 | None | No | 3 |

Blur and the correction of colours are drawn at every level, since a game may tell with them what a player must know. `Emit` gives all it is asked for while there is room.

## What it costs

At 1920 by 1080, `--unpaced`, a release build, in milliseconds a frame, the mean:

| Scene | Discrete GPU, level 10 | Integrated GPU, automatic |
|---|---|---|
| The Baseplate | 1.3 | 7.6 |
| 200 emitters with 50,000 live particles on it | 5.9 | 22.4, at level 5 |
| The effects place, whole | 15.3 | 31.6, at level 5 |

In the effects place the effects take under 1 ms of the frame's work on the processor; most of it is the reading of the place's 928 parts, which move, and the step of its scripts.

## Checks

`crates/scene/tests/all/effects.rs`, `crates/script/tests/all/effects.rs`, and the unit tests in `scene::effects`, `scene::lighting::post`, `render::effects`, `render::lighting::local_lights` and `render::post`. `every_shader_is_valid` reads the shaders with no device.
