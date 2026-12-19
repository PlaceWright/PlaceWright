# Rendering and the player

Part of the [headless core design](../core-design.md): the renderer, the scene it draws and the windowed player. The browser client is in [browser-client.md](browser-client.md).

`placewright-render` holds the `Renderer` trait: `resize`, `set_image(name, &Image)`, `render(&Frame)`, `capture(&Frame)` and `description`. `WgpuRenderer` is the one implementation. It takes a surface target and a size, never a window type, so the same code serves a native window and a browser canvas, and it is made asynchronously because a browser cannot block. The renderer knows nothing of instances, and the core knows nothing of drawing.

## The frame

A `Frame` is plain data describing one picture, with no `wgpu` type in it. Space is right-handed with Y up, in studs. Colours cross the interface in sRGB, as a script writes them.

| Part of a frame | Holds |
|---|---|
| `clear` | The colour behind everything, where there is no sky image |
| `camera` | A `Transform` and the vertical field of view in degrees, as `Camera.CFrame` and `Camera.FieldOfView`. The camera looks along its own -Z. The field of view is held to 1 to 120 |
| `lighting` | The directions towards the sun and the moon, and the `Lighting` properties as a script writes them: `Brightness`, `Ambient`, `OutdoorAmbient`, `ColorShift_Top`, `ColorShift_Bottom`, `GlobalShadows`, `ShadowSoftness`, `ExposureCompensation`, `EnvironmentDiffuseScale` and `EnvironmentSpecularScale`; an optional `Atmosphere` and an optional `Sky` |
| The lighting's `sky` | The names of the six face images and of the sun and moon images, the angular sizes in degrees, `StarCount` and `CelestialBodiesShown` |
| `blocks` | Each a `Transform` for the centre and turn, a size, a `Shape`, a bevel radius in studs, a colour, a transparency, whether it casts a shadow, a `Material`, a `Finish` for each of its six faces, and its surfaces |
| A block's `surfaces` | Each a `Face`, the name of an image, a `Tiling`, a tint and a transparency |
| `pointer` | The mouse pointer, if the picture holds one: the name of an image, where its top left is in pixels from the picture's top left, and its size in pixels. Drawn last, flat, unlit |

- A `Transform` is a position and a row-major rotation, the same layout as the core's `CFrame`.
- `Shape` is what is drawn inside the block's box: `Block`, the box itself; `Head`, an upright cylinder whose top and bottom rims are rounded off, as wide, tall and deep as the box; `Bevelled`, the box with its edges and corners rounded by the block's bevel radius, which is never drawn as more than half its shortest side; `Ball`, the ball that fills the box; `Cylinder`, the cylinder that fills it, round about the block's X axis; `Wedge`, half the box, cut from the bottom of its front (-Z) edge to the top of its back edge; or `CornerWedge`, a third of it, a pyramid on its bottom face whose peak stands over the corner at +X and -Z.
- `Face` is Right, Top, Back, Left, Bottom, Front: the block's +X, +Y, +Z, -X, -Y, -Z, numbered as the `NormalId` enum.
- `Material` is what a block is made of: one for each item of the `Material` enum that a part can have, under the same name, so every item but `Air` and `Water`. `Finish` is what is moulded into a face over the material: `Smooth`, `Studs`, `Inlets`, `Universal` or `Grooves`.
- `Tiling` is `Stretch`, the image once over the whole face, or `Repeat`, one copy for each `studs_per_tile` across and down whatever the size of the face, moved by `offset_studs`.
- An `Image` is rows of RGBA bytes from the top, colour in sRGB, alpha straight. A surface names its image; the host gives the renderer the image under that name with `set_image`. A surface naming an image never given is not drawn.
- Seen from outside the block, an image on a side face has the block's +Y at its top; on the top face it has -Z at its top, on the bottom face +Z. Tiles start at the face's top left corner, seen the same way. `uv_rows` is this mapping.

## Drawing

- Every draw is a mesh that fills the unit cube, once for each instance: one for each `Shape`, all in one vertex buffer made in `mesh`. The ball is 48 sides round and 24 bands from pole to pole, smooth; the cylinder 48 sides round, smooth, with flat ends; the wedges are flat faces. A block is its whole mesh under a white image; a surface is one face of that mesh under its own image, placed by the same arithmetic so it lies at exactly the depth of its block. `plan` turns a frame into the instances and draws without touching the device.
- A corner of a mesh is a place in the unit cube and the way the surface points there. The shader stretches the place to the block's size, then moves it by the instance's bevel radius times that way less twice the place. On the bevelled mesh every corner is a corner of the cube, given once for each way a rounded edge points there, so this draws a true radius in studs on a block of any size; every other mesh is drawn with a radius of zero. A head stretched to its box has its surface tipped to match.
- A face of a head, a ball, a cylinder or a wedge, for an image, is every part of it turned towards that face at all, so an image on the front of a head wraps half way round and one on the top or the front of a wedge lies on its slope. A material's pattern and a finish lie on a slope as on the face it is turned to most: the top, for a slope of a wedge. A face of a bevelled block is the flat face and the nearer half of each edge round it. Either way the image is laid flat over the box's face, as on a block.
- Order: every solid block, one draw for each shape; the surfaces on solid blocks, one draw for each image, shape and face; then each block with a transparency above 0, farthest first, followed by its own surfaces. Only solid blocks write depth.
- A surface's colour is the image's times the tint, and its alpha the image's times one less the transparency. On a solid block the two colours are mixed as sRGB numbers and then lit as the block is, which is what Studio's ground measures as; on a see-through block the surface is blended over what is behind it. The Baseplate's grid is a white mask tinted black at transparency 0.8.
- Depth is 32-bit float, 1 at the near plane (0.5 studs) and 0 at the far (100,000 studs). It is remade on `resize`.
- The picture is drawn with four samples a pixel and resolved to the target.
- Images get mipmaps, made on the processor, and are sampled repeating with anisotropic filtering.
- `capture` draws a frame off screen and returns its pixels as an `Image`. It waits on the device, which a browser cannot do; there it returns an error.
- Blocks are drawn by two shaders made from the same source: one with the materials' patterns and a plain one without them, which compiles in a fraction of the time. A draw with a block of a material that has a pattern in it uses the first; any other uses the plain one, which draws it the same. `has_pattern` in `material.rs` says which materials have one, from the fineness of their patterns that the shader reads too. The pattern is worked out at three points, in a loop, so its code is in the shader once.
- In a browser each block shader is first compiled away from the page: `warm` asks the page's WebGPU for the same pipeline with `createRenderPipelineAsync`, its layout written out as `wgpu`'s is, and `wgpu` makes its own once that is done, from what the browser kept. Until the plain shader is ready only the sky is drawn; until the patterned one is, a material with a pattern is drawn plain. `WgpuRenderer::whole` says whether the last frame drew every block as it looks. Natively both are made at once and every frame is whole. **Proposed.**
- The block and sky shaders begin with `diagnostic(off, derivative_uniformity);`, because they take screen-space derivatives inside branches that differ between pixels, which Chrome's WebGPU refuses without it. **Proposed.**

## Light, shadow and sky

Lighting is worked out in linear light and bent to the screen by a tone curve in the fragment shader; there is no bright intermediate picture. `light::Lit` turns a frame's `lighting` into the numbers the shaders use. Its constants and the tone curve are fitted to colours measured from Studio's picture of the Baseplate at 14:30, 06:30 and midnight, for five part colours, lit and shaded, top and side; public documentation gives no formulas. At 14:30 a part's faces and the ground come out within about 5 of 255 levels of Studio's, shadows about 8 too light.

- **One light.** The sun lights the scene while it is above the horizon, the moon otherwise, at about a fifth of the strength. Its strength is `Brightness` times a constant, tinted by one plus `ColorShift_Top`, and fades out as the body nears the horizon.
- **Ambient.** A surface gets the larger of `Ambient` and `OutdoorAmbient`, plus the sky's own light from the way it faces. The sky's light is six colours, one for each axis direction, summed from small copies of the sky images whenever they change and blended by the surface's normal. This is what makes shade blue.
- **Shine.** Plastic gives a soft glint of the light, and a faint reflection of the sky's light that grows at a glancing view. Every other material has its own roughness, which spreads the glint, and its own share of that reflection.
- **Grain.** Plastic has a fine grain, worked out in the shader from numbers hashed in the block's own space, about 26 bumps to a stud with smaller ones on them, so it stays on a part as it moves. It tips the face the light falls on by a little, not the face shadows are looked up from, and fades out where a pixel covers more than a bump. Its size and strength are fitted to Studio's picture of the Baseplate from close by. `SmoothPlastic` is the same without it.
- **Materials.** Every other material has a pattern of its own, made in the shader from the same hashed numbers and from nothing else: no image is read. `material.wgsl` holds them. A pattern is worked out over each face in studs along the block's own axes, measured from the block's centre, so it stays on a part as it moves and is the same size on a part of any size; each face of a block gets different numbers. It gives three things at a point: what the block's colour is multiplied by, how high the face stands, and how much light of the block's own colour the face gives off. The height is taken at three points a little apart, and its slope tips the face the light falls on. The pattern fades to the material's plain colour where a pixel covers more than a few of its finest marks. Each material also has a tint, in `material.rs`, fitted so that a mid grey block comes out the colour Studio shows it; the part's colour multiplies the whole, as in Studio. The shader works out only the pattern of the material it is drawing.
- **Metal.** `Metal`, `Foil` and `DiamondPlate` take almost no light directly. They mirror the sky's light in their own colour, deepened because the sky's light is a blur and a mirror is not, and under the horizon they mirror a grey for the ground. `CorrodedMetal` is a little of this.
- **Neon and ForceField.** Both shine in their own colour and take no light or shadow. A `ForceField` block is drawn with the see-through blocks whatever its `Transparency`, faint seen square on and stronger at a glance.
- **Glass** is smooth and mirrors more of the sky. `CrackedLava` glows in its cracks with the part's colour.
- **Finishes.** `Studs` is a raised square boss with rounded corners, half a stud across, in the middle of every stud of a face; `Inlets` the same as a hollow with a darker floor; `Universal` the two in turn as a chequerboard; `Grooves` lines along both diagonals two studs apart, broken where they cross. They tip the face as a material's relief does and fade with distance. Studs are counted from a corner of the face, so a part whose size is not whole studs has cut ones along two edges, as Studio shows: from the bottom left of a face seen from outside, and on the top face from the corner at +X and +Z.
- **Shadows.** Three shadow maps of 2048 pixels square cover the view out to 28, 120 and 520 studs. Each is fitted round a sphere about its slice of the view and moved in whole texels, so shadows do not crawl as the camera turns or moves. Only solid blocks whose `CastShadow` is true are drawn into them, the faces turned to the sun only. A point is looked up in the nearest map that holds it. Its edge is 3.75 times `ShadowSoftness` studs wide, 0.75 on the Baseplate, wherever the shadow falls, taken with 48 taps over a disc; that is the width Studio's edges measure, near the caster and far from it, so a small part close to a face shades it only faintly. What shades a point shades it fully only from 2.5 studs towards the light and less the nearer it stands, so a part resting on a face hardly shades the face beside it, as in Studio. In the sun's shadow the sky's light on a point is multiplied by 1.13, 1.09 and 1.05 for red, green and blue and the sky it mirrors by 0.5, fitted to Studio's shadows on grey, white and red parts. `GlobalShadows` false turns them off; the moon's shadows are faint. `shadow::cascades` is the fitting and needs no device.
- **Haze.** With an `Atmosphere`, each stud takes a share of the light set by `Density` and gives back the sky's light from the way one looks, tinted by `Color`.
- **Sky.** Drawn first, behind everything: the six face images, the sun and the moon added on top where `CelestialBodiesShown` is true, each spanning its angular size, and stars from a hash, as many as `StarCount`. As the sun sets the images fade to a near-black blue and the stars come out. A face with no image shows `clear`. Seen from inside, the four side images stand upright; the up image's bottom edge meets the top of the front image, and the down image's top edge meets its bottom. `sky::SkyFace` is this mapping.
- `ExposureCompensation` doubles the light for each step, before the tone curve.

## The scene

`placewright-scene` reads the tree into frame data. `blocks(&DataModel)` walks everything under `Workspace` and gives one block for each instance of a class derived from `BasePart`, except `Terrain`, from its `CFrame`, `Size`, `Color`, `Transparency` and `Material`, and of its [shape](physics.md#shapes): a `Part`'s `Shape`, and a `WedgePart` or a `CornerWedgePart` by its class. A ball's block is a cube as wide as the part's shortest side, and a cylinder's as wide and deep as the shorter of its Y and Z, as Studio shows them. A ball and a cylinder show no surface types. **Proposed:** that last, not compared with Studio. A part that holds a `SpecialMesh` is drawn as the shape its `MeshType` names, whatever its own: `Head` as a head and `Torso` as a bevelled block, with a radius of 0.08 studs and no more than a fifth of the part's shortest side; the shape is as large as the part times the mesh's `Scale` and moved by its `Offset`. A mesh of any other type changes nothing. `Torso` is the bevelled block by our choice. The public documentation names the items of `MeshType` and describes none of them, and no documented property bevels a part. A `Material` the renderer has no look for is plastic. The six surface types (`TopSurface` and the rest) become the faces' finishes on a `Plastic` part alone, because Studio shows them on no other material: `Studs`, `Inlet` and `Universal` as themselves, `Glue` and `Weld` both as `Grooves`, and the rest smooth. A `LocalTransparencyModifier` on a part or a decal takes its share of what the `Transparency` lets through, so 1 hides it. Each `Decal` child with an image becomes a `Stretch` surface from its `Face`, `TextureContent`, `Color3` and `Transparency`; each `Texture` child a `Repeat` surface, with `StudsPerTileU`, `StudsPerTileV`, `OffsetStudsU` and `OffsetStudsV` as well. The image's name is the content reference as the place states it. `camera(&DataModel)` gives the camera `Workspace.CurrentCamera` names. `lighting(&DataModel)` reads the `Lighting` service and its first `Sky` and `Atmosphere` children; a place with no `Lighting` gets plain daylight. The host calls all three every frame; nothing is kept between frames.

The sun goes round the world's Z axis once a day, as `Lighting:GetSunDirection` measures in Studio: with a = 2π × `ClockTime` / 24 and b = `GeographicLatitude` − 23.5°, the direction towards it is (cos b · sin a, −cos b · cos a, sin b). The moon is at (−x, −y, z) of the sun. `sun_direction` and `moon_direction` are these.

## The default character's images

`placewright_scene::avatar` draws the images the default rig's decals name, in code, each 256 pixels square and clear where it draws nothing, so the part's colour shows through. They reach the renderer from the game's [pack](../packs.md) under their content names.

| Content name | On | Shows |
|---|---|---|
| `placewright://avatar/face` | The front of `Head` | Two round eyes with a glint, short brows, an open smile with teeth and a tongue, and a blush on each cheek |
| `placewright://avatar/shirt-front` | The front of `UpperTorso` | A pale band across the chest with a thin line under it, and a round neckline showing skin inside a darker trim |
| `placewright://avatar/shirt-back` | Its back | The band, and a shallow collar |
| `placewright://avatar/shirt-side` | Its two sides | The band |
| `placewright://avatar/sleeve` | The four sides of each upper arm | The band, level with the chest's when the arm hangs, and a darker cuff |
| `placewright://avatar/belt-front` | The front of `LowerTorso` | A leather belt with a brass buckle |
| `placewright://avatar/belt` | Its other three sides | The belt |
| `placewright://avatar/shoe` | The four sides of each foot | A pale sole |

## Placeholder images

The images the Baseplate names are not ours and are never fetched. `placewright_scene::placeholders` draws a stand-in for each in code. The [pack](../packs.md) holds each under an id of our own, such as `placewright://textures/grid`, with the reference the place uses as an alias, and the renderer is given it under that reference. An original image replaces a stand-in by taking its place in the pack.

| Content reference | Used by | Stand-in |
|---|---|---|
| `rbxassetid://6372755229` | `Baseplate.Texture` | `grid()`: 512 pixels square, white, the marks in alpha: a fine line each stud about 0.065 studs wide, a heavy line every 4 studs about 0.18 wide, as Studio shows them, their edges a pixel soft, and every other 4-stud square shaded like a chequerboard |
| `rbxasset://textures/SpawnLocation.png` | `SpawnLocation.Decal` | `spawn_mark()`: 256 pixels square, a near-black sunburst (an open ring with eight rays) on a clear background |
| `rbxassetid://6444884337` | The four sides of `Sky` | `sky(face)`: 512 pixels square, coloured by height alone, from deep blue overhead to pale at the horizon and grey below it, with a little grain. Studio shows no clouds in this sky, so there are none |
| `rbxassetid://6412503613` | The up face of `Sky` | The same, for the up face |
| `rbxassetid://6444884785` | The down face of `Sky` | The same, for the down face |
| `rbxassetid://6196665106` | `Sky.SunTextureContent` | `sun()`: 256 pixels square, a white disc with a soft edge on black |
| `rbxassetid://6444320592` | `Sky.MoonTextureContent` | `moon()`: 256 pixels square, a pale blue-grey disc with darker patches on black |

## The player


`placewright-player <place> [--script <file.luau>]... [--server-script <file.luau>]... [--frames N] [--screenshot <file.png>] [--loading-screenshot <file.png>] [--input <file>] [--fly] [--hidden] [--save <folder>] [--animation <id>=<file.rbxm>]... [--pack <pack>] [--host [--host-address <ip>]]` opens the place in a window. With no place file and no `--join` it plays the game in its [pack](../packs.md#how-a-packaged-game-finds-its-pack), or, with a client's `join.toml` beside it, joins the game that file names. A release build for Windows is a window program, which opens no console ([why and how](../packager.md#the-outputs)). To start, it [wires the roles](roles.md#the-players-wiring) and opens its window on the [loading screen](loading-screen.md); then it logs in, asks the coordinator to join the place, which has the launcher start the game server on a thread of its own and answers with its address and a [ticket](tickets-and-build-id.md#tickets), and connects a [client](client-and-server.md) to that address. The client [joins](client-and-server.md#joining-a-server) with the ticket, which fills its empty tree, [starts its scripts](client-scripts.md#starting-a-client), and runs the `--script` files. When the window closes, the client [leaves](client-and-server.md#leaving) and the run waits for the server to stop.

Each frame it reads the real clock and goes through [one frame of the client](client-and-server.md#one-frame-of-both-sides): what the server sent, the scheduler steps that are due with the simulation inside each, the window's input and the render step. Then it reads the blocks from the client's tree and draws, so the camera is placed from the positions the picture shows. It holds, frees, hides and shows the pointer as `UserInputService.MouseBehavior` and `MouseIconEnabled` ask. The pointer is the one `MouseIcon` names if that is one of the scene crate's `cursors`, and its arrow otherwise. A free pointer is the window system's, wearing that image. A held one is hidden and drawn in the picture instead, as the frame's `pointer`: at the middle under `LockCenter`, where it was first held under `LockCurrentPosition`. So it stays exactly still and is never a frame ahead of the camera. The real pointer is put back under it every frame while the window has the keyboard, and the mouse is read as movement of the device. The picture comes from `Workspace.CurrentCamera`, which the [camera script](client-scripts.md#the-camera-script) moves. Steps are fixed at 1/60 of a second of simulated time, the same as the headless command; a frame feeds in at most a quarter of a second, so a stall is not caught up.

- `--script` runs a file on the client once its scripts have started.
- `--server-script` runs a file on the game server once the place's own scripts have started, before the player joins.
- `--animation` reads an [animation made in Studio](rig-and-animation.md#animations-from-studio) and has the client play it wherever an animation with that id is loaded, as the command's flag of the same name does.
- A folder named `animations` beside the place file replaces the default animations: `idle`, `walk`, `jump` and `fall`, each an [animation made in Studio](rig-and-animation.md#animations-from-studio) saved as `.rbxm` or `.rbxmx`. One that is absent keeps the bundled clip. The default animation script sets each track's priority itself (idle `Idle`, walk `Movement`, jump and fall `Action`), so a replacement layers as the bundled clip does whatever priority it was saved with. It is for running a place from a file during development; an exported game names its replacements in its project file.
- `--frames` closes the window after N frames of the game, counted once the loading screen has gone, for checks. `--screenshot` writes the last frame to a PNG file and needs `--frames` or an `--input` file that closes the window; with `--hidden`, a run that ends at a fault writes the [fault screen](loading-screen.md#faults) there. `--loading-screenshot` writes the loading screen as it last looked once it goes. Recorded input is delivered from when the loading screen has gone.
- `--input` delivers [recorded input](#recorded-input).
- `--host` also takes in friends on the local network: the player [runs a coordinator for them](roles.md#taking-in-friends) and prints `join code <code>` on standard output, and the window's title shows the code. `--host-address` is the address friends reach it at. `--join` takes a friend's [join code](http-api.md#join-codes) as well as a coordinator's address.
- `--pack` reads the game's images and default clips from a client [pack](../packs.md): a folder, a `.pwpack` file, or an `http://` URL of either; with no place file, the game's place too. Without it the player looks for its own pack, and failing that makes the engine's own in memory. The clips are loaded before the window opens, and the images a picture names are asked for as it is first drawn; the [loading screen](loading-screen.md) waits, at most 15 seconds, for those of the first picture. A part whose image has not come is drawn plain.
- `--hidden` keeps the window off the screen. Frames are still drawn and screenshots still taken, so an automated check uses it and disturbs nobody at the machine. A fault ends a hidden run at once, in words on standard error and with a failing exit, with no button to wait for.
- `--fly` is for development: the default control and camera scripts are left out and the picture is seen through the free camera, until a script sets the camera's `CameraType` to `Scriptable`.
- The command fails if anything was written as an error, on either side.

The **free camera** is the player's `fly_camera` module: W, A, S and D fly along and across the look, Q and E go down and up, Shift is faster, and the mouse turns it while the right button is held. It starts 14 studs above the ground and 28 back from the origin, looking at it: the camera a place saved [stays on the server](client-and-server.md#what-a-client-is-told). Scripts neither see it nor move it.

## Recorded input

A file for `--input` is one event a line: the simulated second it is due at, then what happens. The window delivers each at the first frame at or after its time, through `Runtime::push_input`, as it does what a person does; only the translation from the window's own key and button names is passed by.

```text
0.5 key down W
1.5 key up W
1.5 button down Right
1.6 move 200 -40
1.7 button up Right
2.0 wheel 3
2.5 screenshot target/walk.png
3.0 close
```

A key is named as its `KeyCode` item; a button is `Left`, `Right` or `Middle`. `move` is pixels to the right and down, `wheel` is notches away from the user. `screenshot` writes the frame drawn then to a PNG file and `close` ends the run. `#` starts a comment.
