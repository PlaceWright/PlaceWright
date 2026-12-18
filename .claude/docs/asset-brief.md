# Asset brief: the version 1 original assets

Status: **Proposed.** Nothing here is settled until it is confirmed.

This is the brief for making the version 1 assets on the [asset list](baseplate-contents.md#asset-track): seven images, the default rig and four animations. The owner makes them. Property values come from [baseplate-contents.md](baseplate-contents.md). Facts about Roblox come from its public documentation, linked where used. Where that documentation is silent, this brief says so.

## Section map

1. [Clean-room rules for making assets](#clean-room-rules-for-making-assets)
2. [Images](#images)
3. [The default rig](#the-default-rig)
4. [Animations](#animations)
5. [Delivery formats](#delivery-formats)
6. [Checklist](#checklist)
7. [Open questions](#open-questions)

## Clean-room rules for making assets

- **Made from scratch.** Every asset starts from an empty file.
- **No tracing.** No screenshot, export or capture of an original is ever a reference layer, an underlay or a colour-pick source.
- **No imports.** No Roblox mesh, texture, rig, animation or font goes into the art tool, even to be deleted later.
- **No downloads.** The asset ids in baseplate-contents.md are not fetched.
- **Work from the numbers.** The property values in this brief and the public documentation are the reference, not the originals' artwork.
- **Keep the source files** (layered image files, the 3D scene) beside the exported asset.
- **Keep a provenance note per asset:** the tool and its version, the date started, and every third-party brush, texture, font or plugin used, with its licence. Nothing third-party is the simplest note to write.

"Recognisably the Baseplate" means the scene reads the same: a large grey gridded floor, a grey pad with a symbol, a clear daytime sky with a sun. It does not mean matching the originals' artwork.

## Images

Common to all seven:

| | |
|---|---|
| Format | PNG, 8 bits per channel. Lossless, and it carries alpha |
| Colour space | sRGB for colour. Alpha is linear coverage and straight, not premultiplied |
| Size | Square, a power of two, so the renderer can build mipmaps and tile cleanly |

The public documentation gives no sizes or formats for any of these images. The sizes below are our own.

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
- Recognisable needs: a plain square grid of thin dark lines. The cell size and line weights are our own choice.

### Spawn decal

| | |
|---|---|
| Used by | `SpawnLocation.Decal`, top face of the 12 x 12 stud pad |
| Applied | Once, over the whole face. No tint, fully opaque where the image is opaque |
| Size | 512 x 512: about 43 pixels per stud, on a pad a few studs from the camera |
| Channels | RGBA. Transparent background, so the pad's grey (163, 162, 165) shows through |

- A decal takes its size from the face ([Decal][decal]). The face is square, so a square image is not distorted.
- Recognisable needs: one centred, light-coloured symbol on the grey pad that says "you start here". The symbol itself must be our own design, not a redrawing of the original.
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

## The default rig

The [overview](project-overview.md#version-1-scope) asks for "PlaceWright's own original default rig with the standard joint names, replaceable by the developer's `StarterCharacter`".

### What is interface and what is art

| Kind | What | Rule |
|---|---|---|
| Functional interface | Part names, joint names, the hierarchy, the root part's name | Match the public documentation exactly. Developers' animations and scripts find parts and joints by these names |
| Art | Shape, proportions, silhouette, face, colours, surface detail | Entirely original. It must not resemble Roblox's avatars, blocky or otherwise |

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
- New Roblox places build player characters with AnimationConstraint joints in place of Motor6D ([Motor6D][motor6d]). Which engine class our joints use is settled with the rig, as baseplate-contents.md says. It does not change what the owner makes.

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

Recommended build, so the rig fits the scale that 16 and 7.2 were chosen for:

- About 5 studs tall, about 2 wide at the shoulders, about 1 deep. This is a size, not a shape; the proportions inside it are ours.
- 1 unit in the art tool is 1 stud. The rig stands on Y = 0, centred on the origin, upright.
- `HumanoidRootPart` is an invisible box of 2, 2, 1 centred on the torso.
- HipHeight is measured from our own rig: the distance from the soles to the underside of `HumanoidRootPart`. The owner records it in the provenance note. With the sizes above it lands near 2.
- A symmetrical rest pose with arms clear of the body.
- The 15 parts are separate rigid meshes, each with its pivot at its joint. No skinning in version 1.

## Animations

The public editor defaults to 30 frames per second ([Animation Editor][editor]); use it. All four are authored on the default rig and move only the 15 joints. None moves `HumanoidRootPart`: the character controller moves the character, the animation only poses it.

| Animation | Loops | Suggested length | Must do |
|---|---|---|---|
| Idle | Yes | 2 to 4 seconds | A standing pose with slight movement (breathing, weight shift). Feet do not move |
| Walk | Yes | 0.5 seconds (15 frames) for one full cycle of two steps | Carry the body at 16 studs per second with no foot slide |
| Jump | No | 0.3 to 0.5 seconds, then hold the last pose | Leave the ground at once and reach an airborne pose |
| Fall | Yes | 0.5 to 1 second | An airborne pose with slight movement, for a fall that can last several seconds |

- **Looping.** The last frame equals the first. Roblox's editor does not blend from the end back to the start, and recommends copying the first keyframes to the end ([Animation Editor][editor]). Our player is assumed to behave the same.
- **Walk stride.** While a foot is on the ground it must move backwards under the body at 16 studs per second. A cycle of T seconds covers 16 x T studs: 8 studs at 0.5 seconds, so 4 studs per step. That is longer than a 5-stud character's legs can reach, so the cycle needs a moment with both feet off the ground. At this scale the "walk" is a run.
- **Record the authored speed.** The owner notes the speed the cycle was built for. The default animation script plays the walk at `actual speed / authored speed`, so other walk speeds do not slide either.
- **Jump timing.** With gravity 196.2 and jump height 7.2, take-off speed is about 53 studs per second, the top is reached after 0.27 seconds and the character lands after 0.54 seconds on flat ground. There is no room for a crouch before take-off: the jump starts on the key press.
- **The jump hands over to the fall.** The jump's last pose should be close to the fall's first, so the blend is small. Walking off an edge goes straight to the fall.
- **Priority.** Jump and fall override idle and walk; walk overrides idle. Roblox does this with animation priorities ([Animation Editor][editor]).
- The default animation script picks idle when speed is zero, walk when moving on the ground, jump when rising after a jump, and fall when airborne otherwise. It blends between them over a short time, so each animation's first pose should be near neutral.

Roblox's own defaults also include run, fall, climb and swim, and two idle variants ([using animations][using]). Version 1 has only the four above.

## Delivery formats

Recommendations only: the engine's importer does not exist yet.

| Asset | Format | Why |
|---|---|---|
| Images | PNG, as specified above | Lossless, open, with alpha; every tool and Rust image library reads it |
| Rig | glTF 2.0, binary (`.glb`) | An open, documented standard with named nodes and a hierarchy, and mature Rust readers; no licence strings attached to the format |
| Animations | glTF 2.0 animations on the same node names, one file per animation | Same reader as the rig; clips stay separate so one can be replaced alone |
| Source files | The art tool's own format, kept beside the export | Needed for changes and as provenance |

In the rig export, each node is named exactly as its part (`LeftUpperArm`, not `LeftUpperArm_Geo`), nested as in the hierarchy table, with `HumanoidRootPart` as the root node. Joint names need not be in the file: each follows from its child part.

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
| Moon | M4 slice 3 | The same test as the sun |
| Default rig | M4 slice 8 | The export holds 16 nodes with the names and nesting in the table above; it stands on Y = 0 at about 5 studs tall; HipHeight is recorded |
| Idle | M4 slice 8 | It loops with no visible jump from last frame to first |
| Walk | M4 slice 8 | It loops cleanly; moved at the authored speed, a planted foot stays on its spot |
| Jump | M4 slice 8 | The airborne pose is reached within 0.27 seconds and holds well for several seconds |
| Every asset | Before M8 slice 3 | Its source file and provenance note are kept, and the note lists nothing Roblox-owned |

## Open questions

1. **Does this brief stand as the asset scope?** Recommendation: yes, after the points below.
2. **Settled: the rig is 15 rigid parts**, one mesh per body part, joined at the standard joints. No skinning in version 1.
3. **Settled: the sun and moon are additive.** Colour images on black, added to the sky. No transparency channel.
4. **What HipHeight and root part size does Roblox's own default character use?** Not in the documentation read. Recommendation: do not chase it. Derive HipHeight from our rig. If the feel pass (M4 slice 10) needs the number, read the two properties from a running character in Studio as observed behaviour, and copy nothing else.
5. **Which way does the rig face in the export?** Recommendation: record it in the provenance note and let the importer settle it. Any consistent choice works.
6. **Settled: the sky has painted clouds.** They are the owner's own artwork. The side image must still tile horizontally, since one image is used for all four sides, and meet the top image without a seam. Clouds must not be copied or traced from any existing sky.
7. **Settled: there is a fall animation**, a fourth animation beside walk, jump and idle. It loops while the character is in the air and not rising.
8. **Settled: assets live in the repo.** Exports go in `assets/`; source files and a provenance note per asset go in `assets/source/`. The repo is public, so everything there is published.
9. **Are the standard part and joint names acceptable to use?** This is for the legal review. Recommendation: build with them now, as the overview states, and keep the names in one table in code so a change is cheap.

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
