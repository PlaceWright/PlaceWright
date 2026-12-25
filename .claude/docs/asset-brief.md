# Asset brief: the version 1 original assets

Status: **Proposed.** Nothing here is settled until it is confirmed.

This is the brief for making the version 1 assets on the [asset list](baseplate-contents.md#asset-track): seven images, the default rig with the images drawn on it, and its animations. All of them are made in this repo as original work: the rig and the animations written as data, the images drawn in code. Property values come from [baseplate-contents.md](baseplate-contents.md). Facts about Roblox come from its public documentation, linked where used. Where that documentation is silent, this brief says so.

## Section map

1. [Clean-room rules for making assets](#clean-room-rules-for-making-assets)
2. [Images](#images)
3. [The default rig](#the-default-rig)
4. [Animations](#animations)
5. [Character sounds](#character-sounds)
6. [Delivery formats](#delivery-formats)
7. [Checklist](#checklist)
8. [Open questions](#open-questions)

## Clean-room rules for making assets

- **Made from scratch.** Every asset starts from an empty file.
- **No tracing.** No screenshot, export or capture of an original is ever a reference layer, an underlay or a colour-pick source.
- **No imports.** No Roblox mesh, texture, rig, animation or font goes into the art tool, even to be deleted later.
- **No downloads.** The asset ids in baseplate-contents.md are not fetched.
- **Work from the numbers.** The property values in this brief and the public documentation are the reference, not the originals' artwork.
- **Keep the source files** (layered image files, the 3D scene) beside the exported asset.
- **Keep a provenance note per asset:** the tool and its version, the date started, and every third-party brush, texture, font or plugin used, with its licence. Nothing third-party is the simplest note to write.

"Recognisably the Baseplate" means the scene matches what Studio shows as closely as our own drawings allow: the same grid layout, the same colours for ground, pad, symbol, sky and haze, the same sun position and shadows. Colours, layouts and kinds of symbol are matched; the originals' image files are never copied or traced.

## Images

Common to all seven:

| | |
|---|---|
| Format | PNG, 8 bits per channel. Lossless, and it carries alpha |
| Colour space | sRGB for colour. Alpha is linear coverage and straight, not premultiplied |
| Size | Square, a power of two, so the renderer can build mipmaps and tile cleanly |

The public documentation gives no sizes or formats for any of these images. The sizes below are our own.

### Making the images

Geometric images (the grid, the spawn mark, the sun and moon discs) are drawn in code. Painted images, such as the sky's clouds, may be generated with ComfyUI where a server is available; the `comfyui` skill in `.claude/skills/` says how. Prompts describe the picture wanted in plain words and never pass a Roblox image as a reference.

### Grid texture

| | |
|---|---|
| Used by | `Baseplate.Texture`, top face of the 2048 x 2048 stud grey part |
| Applied | One tile covers 8 x 8 studs and repeats 256 times each way. Tinted black, at 20% strength |
| Size | 1024 x 1024: 128 pixels per stud, enough for a crisp line close to the camera |
| Channels | RGBA. RGB pure white; the pattern lives in the alpha channel |

- The image is in effect a mask. The tint is black, so the image's own colour is lost and only its alpha shows, as a darkening of the grey. The documentation says `Color3` is a tint and that only a white image takes the colour freely; it does not give the blend formula ([Decal][decal]).
- A tile size in studs does not change when the part is resized ([Texture][texture]). The documentation does not say where the first tile starts.
- It must tile on all four edges. A line on a tile edge is drawn half on each side.
- Lines sit on whole-stud positions, so parts placed on the grid line up with it.
- It is seen mostly at a shallow angle and far away. Thin lines vanish in mipmaps; keep lines at least 4 pixels wide.
- Recognisable needs the same layout as the original, as seen in Studio: a fine line each stud, a heavier line every 4 studs, and alternate 4-stud squares a little darker, like a chequerboard. The drawing is our own; line widths and shading strength are measured from how Studio shows the ground.

### Spawn decal

| | |
|---|---|
| Used by | `SpawnLocation.Decal`, top face of the 12 x 12 stud pad |
| Applied | Once, over the whole face. No tint, fully opaque where the image is opaque |
| Size | 512 x 512: about 43 pixels per stud, on a pad a few studs from the camera |
| Channels | RGBA. Transparent background, so the pad's grey (163, 162, 165) shows through |

- A decal takes its size from the face ([Decal][decal]). The face is square, so a square image is not distorted.
- Recognisable needs: one centred, near-black sunburst on the pad, the colour and kind of symbol Studio shows. The drawing is our own, not a tracing of the original.
- Leave a clear margin so the symbol does not touch the pad's edge.

### Sky side, top and bottom

| | |
|---|---|
| Used by | `Sky`: one side image for back, front, left and right; one for up; one for down |
| Applied | As the six faces of a cube around the camera. Each face spans 90 degrees |
| Size | 1024 x 1024 each to start. Painted clouds may want 2048; a face fills more than a screen at field of view 70 |
| Channels | RGB, no alpha |

- Each image must be seamless with its neighbours when folded into a cube ([skybox guide][skybox]).
- **The side image must tile horizontally.** Every side's neighbour is another copy of itself, so its left edge must match its right edge.
- **All four edges of the top image meet the top edge of the side image**, and all four edges of the bottom image meet its bottom edge. The simplest way to satisfy this: the side's top row is one flat colour and the top image's border is that colour; the same for the bottom.
- The horizon is the middle row of the side image.
- The guide shows the unfolded cube as a picture only. How the top and bottom images are turned against the sides is not stated in text, so keep both the same under a quarter turn.
- Add light dither to gradients, or 8 bits will band.
- The bottom image is hidden by the baseplate until the player is near the edge or falling. It still needs to exist.
- Recognisable needs: a clear blue daytime sky, lighter towards the horizon. The saved time is 14:30. Clouds are optional; if drawn, keep them off the edges and make them our own.
- Do not paint a sun or moon into the sky. The renderer places them.

### Sun and moon

| | |
|---|---|
| Used by | `Sky.SunTextureId`, `Sky.MoonTextureId` |
| Applied | Drawn by the renderer at the sun's and moon's positions. Each spans 11 degrees ([Sky][sky]: angular sizes are in degrees) |
| Size | 512 x 512 each. 11 degrees is under 200 pixels on a 1080-line screen; the rest is room for glow |
| Channels | RGB on a pure black background, no alpha (see [open question 3](#open-questions)) |

- The whole image spans the 11 degrees, glow included. The disc must be smaller than the image, and the image must fade to black before its edge, or a square shows.
- The documentation does not say how these images are blended with the sky. This brief assumes additive blending, where black adds nothing.
- At 14:30 the sun is about 47 degrees up and in view. The moon is expected to be below the horizon, so it is the lowest-priority image.
- Recognisable needs: a bright, soft-edged sun. A moon that reads as a moon. Both our own drawings; no photograph unless its licence is recorded.

### Terrain materials

Each of the 21 solid terrain materials has three images in `assets/terrain`, named by the lower-case `Enum.Material` name. All three tile on all four sides, and one tile spans 16 studs.

| Image | Size | Channels |
|---|---|---|
| `<name>.png`, the colour | 512 x 512, at most about 520 KB | RGB, sRGB |
| `<name>-normal.png` | 256 x 256 | RGB, linear: the unit normal in the tile's own frame, each part as 0.5 + 0.5 times it. Red is along the image to the right, green up the image (the OpenGL convention), blue out of the face |
| `<name>-roughness.png` | 256 x 256 | One grey channel, linear: 0 smooth, 1 rough |

- Made by `assets/source/make_terrain_tiles.py`, whose notes give each step. Natural materials start from an image generated from a prompt of our own, kept as `assets/source/terrain/<name>-<seed>.json`. Brick, pavement and wood planks are laid out in code, so their joints are straight and tile exactly, each brick, paver or plank taking its surface from a generated close-up. The normal and roughness images are derived from a height: the colour's brightness, or a pattern's own height.
- Feature sizes, measured on Studio's swatches seen from straight above: a brick 1 stud by half a stud with its mortar, 16 to a course; a herringbone paver 1 by half a stud; a plank 1 stud wide and 8 long, with thin pale joints; sand ripples about 0.6 studs apart; cobbles about 0.8 studs across; sandstone's crack cells 1 to 2 studs; cracked lava's plates about 1 stud between thin red cracks.
- The engine's pack holds all three, the maps under the colour's id with `-normal` and `-roughness` after it. The renderer reads the normal map's red and green only and works out blue, and the roughness map's red, so a map saved as RGB or grey reads the same. The normal's slopes are in studs of height for each stud, so the relief is as deep as the height it was made from.
- Each colour is one mean for the whole image, set until our swatch, seen from the same camera as Studio's in a playtest, was within about 8 levels of 255 of it in each channel. Nothing else is taken from Studio: a Studio capture is never an input to the generator, a crop of one is never used, and no Roblox texture is downloaded.
- [Studio shows another image on steep faces](terrain-place.md#the-steep-faces) of some materials. `assets/terrain/sides` holds ours for grass, sand, glacier, sandstone, asphalt, ice and pavement, the same three images each; leafy grass shows grass's. Pavement's is its own pavers with generated moss laid over them. Each colour was set the same way, on a wall of each material beside Studio's, to within 2 levels. The pack holds them under the material's id with `-side` after it.
- Not made: limestone's and slate's side images, which differ from their tops by a shade.

## The default rig

The [overview](project-overview.md#version-1-scope) asks for "PlaceWright's own original default rig with the standard joint names, replaceable by the developer's `StarterCharacter`".

### What is interface and what is art

| Kind | What | Rule |
|---|---|---|
| Functional interface | Part names, joint names, the hierarchy, the root part's name | Match the public documentation exactly. Developers' animations and scripts find parts and joints by these names |
| Art | Shape, proportions, silhouette, face, hair, clothes, colours | A blocky figure of the standard R15 build: part sizes and joint places as measured on a default R15 character in Studio, so that developers' animations pose it as they intend. A rounded head and bevelled edges. The face and clothes are our own drawings, and it has no hair yet: no Roblox face, hair, clothing or logo is copied or traced |

Whether using the standard names is acceptable is a question for the [legal review](project-overview.md#legal-review), under "How far can API compatibility go?". This brief takes no view on it.

### Parts and joints

An R15 character is a Model holding a Humanoid, a root part named `HumanoidRootPart`, and 15 visible parts; `Head` must connect to `UpperTorso` ([Humanoid][humanoid]). The 15 part names and the hierarchy are in the [body specification][spec]; the joint names and the part each joint sits in are in the [R15 conversion guide][r15].

| Part | Parent part in the hierarchy | Joint name | Joint sits in |
|---|---|---|---|
| HumanoidRootPart | none (the root) | | |
| LowerTorso | HumanoidRootPart | Root | LowerTorso |
| UpperTorso | LowerTorso | Waist | UpperTorso |
| Head | UpperTorso | Neck | Head |
| LeftUpperArm | UpperTorso | LeftShoulder | LeftUpperArm |
| LeftLowerArm | LeftUpperArm | LeftElbow | LeftLowerArm |
| LeftHand | LeftLowerArm | LeftWrist | LeftHand |
| RightUpperArm | UpperTorso | RightShoulder | RightUpperArm |
| RightLowerArm | RightUpperArm | RightElbow | RightLowerArm |
| RightHand | RightLowerArm | RightWrist | RightHand |
| LeftUpperLeg | LowerTorso | LeftHip | LeftUpperLeg |
| LeftLowerLeg | LeftUpperLeg | LeftKnee | LeftLowerLeg |
| LeftFoot | LeftLowerLeg | LeftAnkle | LeftFoot |
| RightUpperLeg | LowerTorso | RightHip | RightUpperLeg |
| RightLowerLeg | RightUpperLeg | RightKnee | RightLowerLeg |
| RightFoot | RightLowerLeg | RightAnkle | RightFoot |

- **Part names matter most.** The animation system matches each joint to an animation channel by the name of the joint's child part ([Motor6D][motor6d]). A misnamed part will not animate.
- Each joint is a Motor6D whose parent part is `Part0` and whose child part is `Part1` ([Motor6D][motor6d]). The guide gives the part each joint sits in; that part is the child.
- The Head joint is at the base of the neck ([body specification][spec]).
- In the body specification's source-file naming, meshes carry a `_Geo` suffix and the skeleton has `Root` and `HumanoidRootNode` above `LowerTorso`. Those are import conventions for Roblox's importer, not names in the running character. Our export names are in [delivery formats](#delivery-formats).
- The documentation also describes optional extra joints (spine, clavicles, fingers, toes) and face controls. Version 1 uses none of them.
- **Proposed:** the default rig's joints are `Motor6D`. New Roblox places build player characters with AnimationConstraint joints in place of Motor6D ([Motor6D][motor6d]), so this departs from what Roblox does now. The reason: `Motor6D` is the long-documented joint, its placement rule is one line, and scripts that reach for `Waist.C0` or `Neck.Transform` find what they expect. The rig data names no class, so changing it later touches the builder only.

### Attachments

Not needed for version 1: the Baseplate has no accessories and no tools.

For later: accessory attachments sit on named parts (for example hat and hair on `Head`, grip on each hand), and the body specification lists 19 with an `_Att` suffix in source files ([body specification][spec]). Joint attachments have names ending in `RigAttachment`, in same-named pairs on the two parts a joint connects ([Humanoid][humanoid], under `BuildRigFromAttachments`). The pages read give the suffix rule but not the full list of names.

### Dimensions

| Fact | Value | Source |
|---|---|---|
| Walk speed | 16 studs per second | baseplate-contents.md; [Humanoid][humanoid] |
| Jump height | 7.2 studs | baseplate-contents.md; [Humanoid][humanoid] |
| Root part height above ground when standing (R15) | `0.5 * RootPart.Size.Y + HipHeight` | [Humanoid][humanoid] |
| Default HipHeight | Not stated. R15 has "a suitable hip height preset" | [Humanoid][humanoid] |
| Root part size | Not stated. A code sample uses 2, 2, 1 | [Humanoid][humanoid] |
| Usual character height | "Around 5 studs" for classic proportions, "around 6 to 6.5" for more human ones | [Avatar settings][avatar] |
| Allowed whole-body box, width / height / depth | 1.0 / 4.0 / 0.5 minimum, 8.0 / 10.0 / 4.0 maximum | [body specification][spec] |

### The rig as built

The rig is `assets/rigs/default.rig`: a blocky figure of fifteen parts, written by hand as text. The numbers are those measured on a default R15 character in Studio: each joint's place seen from the two parts it joins, and each part's size. A part's centre follows from the joints, so both of a joint's offsets are exact.

| | |
|---|---|
| Height | 5.456 studs, standing on Y = 0, centred on the origin |
| Width and depth | 3.95 across the arms, 1.94 across the chest, 1.16 deep at the head |
| Facing | -Z, so its right side is +X: the root part's look direction is the way the character faces |
| `HumanoidRootPart` | 2 by 2 by 1, centred at height 3.191, fully transparent |
| HipHeight | 2.191: from the soles to the underside of `HumanoidRootPart` |
| Rest pose | Upright and symmetrical, arms straight down against the body, no part turned |
| Shapes | The head is a rounded head: an upright cylinder with its rims rounded off. Every other part is a block with bevelled edges. Neighbouring parts overlap, as the measured ones do |
| Material | Smooth plastic |
| Colours | Light skin on the head, forearms and hands; a teal shirt on the chest and upper arms; dark slate trousers on the hips and legs; dark brown shoes. Our own choice |
| Drawn on | A face on the front of the head; a pale band round the chest and sleeves, a neckline and cuffs; a belt with a buckle; a pale sole round each shoe. The images are listed in [design/rendering.md](design/rendering.md#the-default-characters-images) |
| Hair | None yet |

| Part | Size | Centre | Its joint turns at |
|---|---|---|---|
| Head | 1.159, 1.182, 1.161 | 0, 4.865, 0 | 0, 4.289, 0 |
| UpperTorso | 1.943, 1.698, 1.004 | 0, 3.44, 0 | 0, 2.591, 0 |
| LowerTorso | 1.991, 0.401, 1.004 | 0, 2.391, 0 | 0, 2.191, 0 |
| Left and RightUpperArm | 1.001, 1.242, 1.002 | 1.473 to the side, 3.619, 0 | 0.972 to the side, 4.038, 0 |
| Left and RightLowerArm | 0.993, 1.118, 0.994 | 1.473 to the side, 2.989, 0 | 1.473 to the side, 3.264, 0 |
| Left and RightHand | 0.984, 0.316, 1.028 | 1.473 to the side, 2.325, 0 | 1.473 to the side, 2.457, 0 |
| Left and RightUpperLeg | 0.993, 1.363, 0.973 | 0.498 to the side, 1.72, 0 | 0.498 to the side, 2.191, 0 |
| Left and RightLowerLeg | 0.985, 1.301, 0.965 | 0.498 to the side, 0.858, 0 | 0.498 to the side, 1.271, 0 |
| Left and RightFoot | 0.989, 0.312, 1.001 | 0.498 to the side, 0.156, 0 | 0.498 to the side, 0.262, 0 |

The left side is -X. A leg is 0.92 from hip to knee, 1.009 from knee to ankle and 0.262 from ankle to sole, so it is straight when the rig stands. The forearms and shins are 0.008 narrower than measured and the feet 0.02, so that no two faces of overlapping parts lie in one plane.

## Animations

All are in `assets/animations/`, authored on the default rig. They move only the 15 joints. None moves `HumanoidRootPart`: the character controller moves the character, the animation only poses it. A clip is keyframes at times in seconds, not frames, so it has no frame rate.

| Animation | File | Loops | Length | Priority | What it does |
|---|---|---|---|---|---|
| Idle | `idle.anim` | Yes | 3 seconds | Idle | Slow breathing and a little drift of the arms. The legs are not keyed, so the feet do not move |
| Walk | `walk.anim` | Yes | 0.5 seconds for one cycle of two steps | Movement | Carries the body at 16 studs per second. Made by `assets/source/make_walk.rs` |
| Jump | `jump.anim` | No | 0.3 seconds | Action | The arms are thrown up by 0.12 seconds, then the body settles into the fall's first pose |
| Fall | `fall.anim` | Yes | 0.6 seconds | Action | Arms out and a little up, clear of the head, legs loose, the two sides trading places |
| Swim | `swim.anim` | Yes | 1 second for one stroke | Movement | A breaststroke for a body the controller has laid flat: the arms stretch ahead, sweep out and back and fold under the chest while the knees draw up and kick. Authored at 11.5 studs per second. Made by `assets/source/make_swim.rs` |
| Swim idle | `swimidle.anim` | Yes | 3 seconds | Movement | Treading water, upright: the arms scull out to the sides and the legs pedal in turn. Made by `assets/source/make_swim.rs` |
| Climb | `climb.anim` | Yes | 0.6 seconds for two reaches | Movement | Hand over hand, the leg across from the reaching arm drawn up. Authored at 8 studs per second |
| Sit | `sit.anim` | Yes | 3 seconds | Movement | Thighs level, shins down, breathing slowly |
| Tool held | `toolnone.anim` | Yes | 1 second | Action | The right arm straight ahead, and nothing else |
| Tool slash, tool lunge | `toolslash.anim`, `toollunge.anim` | No | 0.45 and 0.6 seconds | Action2 | A cut down across the body; a thrust ahead. Both start and end where a tool is held |
| Wave, point, laugh, cheer | `wave.anim`, `point.anim`, `laugh.anim`, `cheer.anim` | No | 1.6 to 2.4 seconds | Action | Emotes that end as they begin |
| Dances | `dance.anim`, `dance2.anim`, `dance3.anim` | Yes | 1.2 to 2 seconds | Action | Three dances on the spot, both feet on the ground |

Each has a form for a body of six parts in `assets/animations/classic/`, made from the one here by `assets/source/make_classic.rs`.

- **Looping.** The last keyframe equals the first. Roblox's editor does not blend from the end back to the start, and recommends copying the first keyframes to the end ([Animation Editor][editor]). Our player does not blend there either.
- **Walk stride.** While a foot is on the ground it must move backwards under the body at 16 studs per second. A cycle of 0.5 seconds covers 8 studs, 4 per step. That is longer than this character's legs can reach, so at this scale the "walk" is a run: each foot is down for 0.15 of the cycle, 0.075 seconds and 1.2 studs, the left from 0 and the right from 0.25 seconds, and both are in the air in between. The generator places each ankle on such a path and solves the hip and knee for it. A test holds a planted foot's speed to within 5% of 16 over any 1/160 second and 1% over the stance, and its sole to within 0.02 studs of the ground.
- **The authored speed is in the clip:** `authored-speed 16`. The default animation script plays the walk at `actual speed / authored speed`, so other walk speeds do not slide either.
- **Jump timing.** With gravity 196.2 and jump height 7.2, take-off speed is about 53 studs per second, the top is reached after 0.27 seconds and the character lands after 0.54 seconds on flat ground. There is no room for a crouch before take-off: the jump starts on the key press.
- **The jump hands over to the fall.** The jump's last pose is the fall's first. Walking off an edge goes straight to the fall.
- **Priority.** Jump and fall override idle and walk; walk overrides idle. Roblox does this with animation priorities ([Animation Editor][editor]), and each clip states its own.
- The default animation script picks idle when speed is zero, walk when moving on the ground, jump when rising after a jump, and fall when airborne otherwise. It blends between them over a short time. It climbs, sits, swims and holds tools as well.

Roblox's own defaults have a run and two idle variants ([using animations][using]). Ours have one idle, and one clip for a walk and a run.

## Character sounds

All are in `assets/sounds/`, mono, 16-bit WAV. `sounds.luau` plays them; [when](design/sound.md#the-characters-sounds) is as seen in Studio, and the clips are made from scratch: no Roblox sound was copied, recorded or matched by ear.

| File | Loops | Length | What it is |
|---|---|---|---|
| `running.wav` | Yes | 1.2 seconds, played at 1.85 times the speed | Two footsteps, a little unlike |
| `climbing.wav` | Yes | 1 second | Four soft knocks |
| `swimming.wav` | Yes | 2 seconds, played at 1.6 times the speed | Two strokes through water |
| `falling.wav` | Yes | 3 seconds | Wind |
| `jumping.wav` | No | 0.32 seconds | A light rush of air |
| `landing.wav` | No | 0.4 seconds | A thud |
| `splash.wav` | No | 1.1 seconds | A splash and bubbles |
| `getting_up.wav` | No | 0.45 seconds | A rustle |
| `death.wav` | No | 0.32 seconds | Made with a sound-effect model and trimmed |

**Proposed:** every clip but the death sound is made from noise and tones by `assets/source/make_sounds.py`, as a stand-in until the owner makes or picks others. A file of the same name takes its place.

## Delivery formats

The image format is a recommendation: nothing loads an image file yet. The rig and animation formats are what the engine reads.

| Asset | Format | Why |
|---|---|---|
| Images | PNG, as specified above | Lossless, open, with alpha; every tool and Rust image library reads it |
| Rig | Our own text format, `.rig`: one line for each part and each joint | Boxes and pivots need no mesh format. Text is written by hand, shows in a diff, needs no dependency and is read from memory by client-safe code |
| Sounds | WAV, 16-bit, mono | Read with no decoder, and loops with no gap |
| Animations | Our own text format, `.anim`: keyframes of joint turns in degrees and moves in studs, one file per animation | The same reasons; clips stay separate so one can be replaced alone |
| Source files | A hand-written text asset is its own source; a generated one has its generator in `assets/source/`, beside the provenance note | Needed for changes and as provenance |

The two text formats are described in [design/rig-and-animation.md](design/rig-and-animation.md). In the rig file each part is named exactly as in the hierarchy table (`LeftUpperArm`, not `LeftUpperArm_Geo`), and each joint names its parent and child part. A developer's own character does not use these formats: it comes in the place file as a `StarterCharacter`. When rigs become meshes, glTF 2.0 is the format to look at first: open, documented, with named nodes and mature Rust readers.

## Checklist

The roadmap's [asset track](roadmap.md#tracks-that-run-alongside) asks for textures and sky by M4 slice 1, and the rig and animations by M4 slice 5. The slice in the table is where each is first used.

| Asset | First used in | Done when |
|---|---|---|
| Grid texture | M4 slice 2 | Tiled 3 x 3 in an image tool it shows no seam; lines are still visible at one eighth size |
| Spawn decal | M4 slice 2 | The background is transparent and the symbol is centred with a margin |
| Sky side | M4 slice 3 | Placed beside a copy of itself, no seam shows |
| Sky top | M4 slice 3 | Each of its four edges, placed against the top of the side image, shows no seam |
| Sky bottom | M4 slice 3 | Each of its four edges, placed against the bottom of the side image, shows no seam |
| Sun | M4 slice 3 | On a blue background with additive blending, no square edge shows |
| Terrain materials | Release 1.7 | Each colour, normal and roughness image tiles with no seam, and each material, seen beside Studio's from the same camera, has its character and feature size |
| Moon | M4 slice 3 | The same test as the sun |
| Default rig | M4 slice 8 | Made. The file holds 16 parts with the names and nesting in the table above; it stands on Y = 0 at 5.456 studs tall; HipHeight is in the file |
| Idle | M4 slice 8 | Made. It loops with no jump from last keyframe to first |
| Walk | M4 slice 8 | Made. It loops cleanly; moved at the authored speed, a planted foot stays on its spot |
| Jump | M4 slice 8 | Made. The arms are up within 0.12 seconds and it ends on the fall's first pose |
| Fall | M4 slice 8 | Made. It loops with no jump from last keyframe to first |
| Swim, swim idle | Release 1.7 | Made. Each loops with no jump from last keyframe to first, and the stroke moves both sides alike |
| Rig and animations in motion | M4 slice 10 | The owner has seen them move in the window and finds them good enough |
| Every asset | Before M8 slice 3 | Its source file and provenance note are kept, and the note lists nothing Roblox-owned |

## Open questions

1. **Does this brief stand as the asset scope?** Recommendation: yes, after the points below.
2. **Settled: the rig is 15 rigid parts**, one mesh per body part, joined at the standard joints. No skinning in version 1.
3. **Settled: the sun and moon are additive.** Colour images on black, added to the sky. No transparency channel.
4. **Proposed: HipHeight is 2.191 and the root part is 2 by 2 by 1.** Both are what a default R15 character measures in Studio; the hip height is what its joints add up to, against the 2.192 its `Humanoid` reports.
5. **Proposed: the rig faces -Z.** That is the look direction of a part, so the root part's `CFrame.LookVector` is the way the character faces, as on Roblox.
6. **Settled: the sky has painted clouds.** They are the owner's own artwork. The side image must still tile horizontally, since one image is used for all four sides, and meet the top image without a seam. Clouds must not be copied or traced from any existing sky.
7. **Settled: there is a fall animation**, a fourth animation beside walk, jump and idle. It loops while the character is in the air and not rising.
8. **Settled: assets live in the repo.** Exports go in `assets/`; source files and a provenance note per asset go in `assets/source/`. The repo is public, so everything there is published.
9. **Are the standard part and joint names acceptable to use?** This is for the legal review. Recommendation: build with them now, as the overview states. The names are in one place, the rig file, so a change is cheap.
10. **Proposed: the default rig's joints are `Motor6D`,** not the AnimationConstraint joints new Roblox places use. See [parts and joints](#parts-and-joints).
11. **Is the rig's look good enough for version 1?** Its colours, face, clothes and the animations are a first pass, judged from still pictures only. It has no hair yet.
12. **A `SpecialMesh` of type `Torso` bevels a part.** The default rig's parts are bevelled that way, and its head rounded by one of type `Head`. Roblox's documentation names both types and describes neither; see [design/rendering.md](design/rendering.md#the-scene).

[decal]: https://create.roblox.com/docs/reference/engine/classes/Decal
[texture]: https://create.roblox.com/docs/reference/engine/classes/Texture
[sky]: https://create.roblox.com/docs/reference/engine/classes/Sky
[skybox]: https://create.roblox.com/docs/environment/skybox
[humanoid]: https://create.roblox.com/docs/reference/engine/classes/Humanoid
[motor6d]: https://create.roblox.com/docs/reference/engine/classes/Motor6D
[spec]: https://create.roblox.com/docs/art/characters/specifications
[r15]: https://create.roblox.com/docs/characters/r6-only-to-r15-only
[avatar]: https://create.roblox.com/docs/studio/avatar-settings
[editor]: https://create.roblox.com/docs/animation/editor
[using]: https://create.roblox.com/docs/animation/using
