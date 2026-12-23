# The rig and animation

Part of the [headless core design](../core-design.md): the rig and clip formats, joints, bundled content and playback.

`placewright-rig` holds the rig and clip formats, the joints, and animation playback. It reads text from memory and knows nothing of files or scripts. The script crate puts the playback behind `Animator` and `AnimationTrack`.

## The rig format

A rig is text: one line for each part and each joint. The first line is `placewright-rig 1`; `#` starts a comment.

```text
name DefaultRig
root HumanoidRootPart
hip-height 2
part <Name> size <x y z> at <x y z> color <r g b> [transparency <t>] [shape head | bevel]
joint <Name> <parent part> <child part> at <x y z>
image <Name> <part> <face> <content name>
```

- Positions are studs in the rest pose: upright on Y = 0, centred on the origin, facing -Z. A part's `at` is its centre; a joint's `at` is where it turns. Colours are 0 to 255. No part is turned in the rest pose.
- A joint's `C0` is its pivot seen from the parent part's centre, and its `C1` the pivot seen from the child's. Neither turns anything, so one pivot and the two centres state both exactly.
- `shape head` draws a part as a head and `shape bevel` as a block with bevelled edges; see [the scene](rendering.md#the-scene). An `image` is a decal on one face of a part: `Right`, `Top`, `Back`, `Left`, `Bottom` or `Front`.
- The joints must make one tree from the root that reaches every part, each joint after the one that holds its parent. A file that does not is refused, with the line of a mistake where there is one.
- It is our own format because a rig of simple shapes needs no mesh format: text is written by hand, shows in a diff, and needs no dependency.

`Rig::parse(&str)` reads one. `Rig::build(&mut DataModel)` makes it in the tree and returns a `Model` with no parent:

- a `Part` of `SmoothPlastic` for each part, named as the file names it, at its rest place, with `CanCollide` false, smooth top and bottom faces and, for all but the root, `Massless` true;
- a `SpecialMesh` named `Mesh` inside each part with a shape, its `MeshType` `Head` or `Torso`;
- a `Decal` for each image, inside its part, with `Face` and `TextureContent`;
- a `Motor6D` for each joint, inside its child part, with `Part0`, `Part1`, `C0` and `C1`;
- a `Humanoid` with the rig's `HipHeight` and `RigType` R15, holding an `Animator`;
- the root part as the model's `PrimaryPart`.

That is a [character](character.md#what-a-character-is) as the controller finds one. Whoever spawns it sets the root part's `CFrame` and the `Humanoid`'s numbers, and gives it a parent.

**Proposed:** the joints are `Motor6D`. New Roblox places build characters with AnimationConstraint joints; `Motor6D` is the long-documented joint with a one-line placement rule, and the rig format names no class, so the choice is the builder's alone.

The default rig is `assets/rigs/default.rig`: the fifteen documented R15 parts and `HumanoidRootPart`, with the joints where a default R15 character has them, 5.456 studs tall, with a `HipHeight` of 2.191. The head is a head, every other part is bevelled, and the face and the clothes are [images](rendering.md#the-default-characters-images). Its sizes are in the [asset brief](../asset-brief.md#the-rig-as-built).

## Joints

A `Motor6D` holds its `Part1` to its `Part0`: `Part1.CFrame = Part0.CFrame * C0 * Transform * C1:Inverse()`. `Transform` is what animation writes; a joint nothing has posed has none.

`placewright_rig::assemble(&mut DataModel)` places every jointed part under `Workspace`, and `assemble_under` does so under any instance:

- A joint counts if it is enabled and both its parts are parts.
- A part that joints hang from and that no joint holds is the root of its assembly. It stays where it is; every part joined to it, directly or through others, is placed from it.
- The moves are written with `set_quietly`, as the simulation's are, so `Changed` does not fire for them.
- A part held by two joints goes where the first to reach it puts it. A ring of joints with no root is left alone.

The [physics sync](physics.md#keeping-it-in-step-with-the-tree) makes one body of a root and what its joints hold, each part where its joint puts it. In a character the controller's capsule stands for all of them, and its limbs are placed here alone.

## The clip format

A clip is text: keyframes of joint poses. The first line is `placewright-animation 1`.

```text
name walk
length 0.5
looped true
priority Movement
authored-speed 16
at <seconds> [<easing>]
  <Part> [rot <x y z>] [pos <x y z>]
```

- Each `at` starts a keyframe; the lines after it pose joints at that time. A joint is named by the part it moves, its `Part1`, as Roblox matches a joint to an animation.
- `rot` is degrees, turned as `CFrame.Angles(x, y, z)`; `pos` is studs. Together they are the joint's `Transform`.
- A keyframe's easing shapes the way from it to the joint's next keyframe; it is linear if not given. It is `linear`, `constant`, or `cubic`, `elastic` or `bounce` with `-in`, `-out` or `-in-out`, named as `TweenService` names its curves. `constant` holds, then jumps.
- A joint a keyframe leaves out is not keyed there. Before its first keyframe and after its last, a joint holds that pose. A joint the clip never names is not moved by it.
- `priority` is an item of `AnimationPriority`. `authored-speed` is the speed in studs per second at which the clip's feet do not slide.
- Between two keyframes the move is a straight line and the turn the shortest one, at a steady rate before easing.

`Clip::parse(&str)` reads one; `Clip::sample(part, time)` gives a joint's pose. A clip also holds markers, each a time, a name and, for a marker that is not a named keyframe, a value. Only [animations from Studio](#animations-from-studio) have them: the text has no way to write one.

## Bundled content

The default rig and eleven clips are compiled into the rig crate from `assets/`, and `placewright_rig::bundled` gives them parsed. Each has a content name of our own:

| Content name | File | Length | Loops | Priority |
|---|---|---|---|---|
| `placewright://rigs/default` | `assets/rigs/default.rig` | | | |
| `placewright://animations/idle` | `assets/animations/idle.anim` | 3 | Yes | Idle |
| `placewright://animations/walk` | `assets/animations/walk.anim` | 0.5 | Yes | Movement |
| `placewright://animations/jump` | `assets/animations/jump.anim` | 0.3 | No | Action |
| `placewright://animations/fall` | `assets/animations/fall.anim` | 0.6 | Yes | Action |
| `placewright://animations/swim` | `assets/animations/swim.anim` | 1 | Yes | Movement |
| `placewright://animations/swimidle` | `assets/animations/swimidle.anim` | 3 | Yes | Movement |
| `placewright://animations/sit` | `assets/animations/sit.anim` | 3.2 | Yes | Movement |
| `placewright://animations/climb` | `assets/animations/climb.anim` | 0.6 | Yes | Movement |
| `placewright://animations/toolnone` | `assets/animations/toolnone.anim` | 0.5 | Yes | Idle |
| `placewright://animations/toolslash` | `assets/animations/toolslash.anim` | 0.45 | No | Action |
| `placewright://animations/toollunge` | `assets/animations/toollunge.anim` | 0.5 | No | Action |

`assets/rigs/classic.rig` is a plain R6 body of our own, for `Players:CreateHumanoidModelFromDescription` asked for one.

An `Animation` whose `AnimationId` is one of these names loads that clip. `Runtime::add_animation(name, Clip)` makes another clip loadable under another name. An asset id is matched however Roblox's documentation writes it: `rbxassetid://123` and an `asset` address with `id=123` on any `roblox.com` host, in any case and with `http` or `https`, are one name. `placewright_core::value::asset` holds the rule, and sounds use it too. The [pack](../packs.md) holds the rig and the clips under these names; a client loads the clips from it before its scripts start and adds each with `add_animation`, so the compiled ones play only if the pack's cannot be had. Nothing reads the rig's content name yet.

## Animations from Studio

A developer's animations are made in Studio's Animation Editor for an R15 character and saved as a `KeyframeSequence`. `placewright_place::read_animation(bytes)` reads a model file holding one, binary or XML, into a `Clip`; `read_animation_with_report` also lists what it left out. It takes bytes, not paths.

- The first `KeyframeSequence` in the file is the animation. Its `Name`, `Loop` and `Priority` become the clip's; its length is the time of its last `Keyframe`, as the [`KeyframeSequence` reference](https://create.roblox.com/docs/reference/engine/classes/KeyframeSequence) states. Keyframes are sorted by `Time`.
- Every `Pose` under a keyframe, however deep, keys the joint whose `Part1` has the pose's name, at the keyframe's time, with its `CFrame` as the joint's `Transform` ([`Pose`](https://create.roblox.com/docs/reference/engine/classes/Pose)). The nesting follows the rig's joints and adds nothing. A pose with a `Weight` of 0 keys nothing: Studio saves one for the root part and for a joint that is not keyed at that time, to hold the poses under it. A joint posed twice in one keyframe keeps the first.
- A pose's `EasingStyle` and `EasingDirection` shape the way to the joint's next key. `PoseEasingDirection` names `In` and `Out` the other way round from `TweenService` ([`PoseEasingDirection`](https://create.roblox.com/docs/reference/engine/enums/PoseEasingDirection)), so a pose's `Out` is a clip's `-in` curve. `Cubic` and `CubicV2` are both cubic. `Constant` holds whatever the direction.
- A keyframe not named `Keyframe` becomes a marker with its name, and a `KeyframeMarker` a marker with its name and `Value`.
- Left out: `NumberPose`s, which drive the face's controls, and the `Folder`s that hold them; `AnimationRigData`; and any other class. Poses that name no part of the rig, such as the bones and attachments of a skinned body, are kept in the clip and move nothing.
- A file with no `KeyframeSequence` but a `CurveAnimation` is refused as not supported yet.

The default R15 animations of Roblox's avatar play on the default rig: the 15 joints are matched by name and the bodies agree on a `HipHeight` of 2. A test reads each from the folder `PLACEWRIGHT_ROBLOX_ANIMATIONS` names, when it names one, plays it for its length, and checks that every joint stays attached, no value is lost, looped ones loop and the others stop. The files are never in the repo and are kept for that test only; [the decision log](../../history/decisions.md) has the rule.

The reader lives in `placewright-place`, which is not client-safe, so the browser client cannot read a model file. The packager is to turn each animation into our [clip format](#the-clip-format) when it packs a game, and ship that text under the asset's id; the client reads only text. That needs a writer for the clip format, and markers in it, which do not exist yet.

## Playback

`placewright_rig::Animator` plays clips for one rig. It touches neither the tree nor a clock: the caller advances it and takes the pose.

- `load(clip)` makes a track. A track has a time, a speed, a weight, the weight it is fading towards, and its own `looped` and `priority`, which start as the clip's.
- `play(track, fade, weight, speed)` fades the weight to `weight` over `fade` seconds. A track that was not playing starts from the beginning.
- `stop(track, fade)` fades the weight to zero. The track is no longer playing at once, and goes on moving joints until its weight is zero.
- `advance(dt)` moves every track on and reports `DidLoop`, `Stopped`, `Ended`, and `Reached` for each marker a playing track passes, after the time it was at and up to the time it reaches. A looped track wraps round. A track that does not loop holds its last pose and stops itself with a fade of 0.1 seconds, which starts at the next call.
- `pose()` gives each joint its mixed pose. For one joint, the tracks of the highest priority that move it are mixed by their weights. If those weights add up to less than one, what is left goes to the next priority down in the same way, and what is left at the bottom to the rest pose. Weights that add up to more than one are shares of the whole.
- Priorities run `Core`, `Idle`, `Movement`, `Action`, `Action2`, `Action3`, `Action4`, lowest first.

## The script API of animation

- **`Animator:LoadAnimation(animation)`** gives a new `AnimationTrack`, an instance with no parent. An `AnimationId` that names no clip warns `Animation "x" is not known; its track is empty` and gives a track of length 0. Nil raises `Argument 1 missing or nil`; an instance that is not an `Animation` raises `Unable to cast Instance to Animation`.
- **`Animator:GetPlayingAnimationTracks()`** lists the tracks that are playing.
- **`AnimationTrack:Play(fadeTime, weight, speed)`**, **`:Stop(fadeTime)`**, **`:AdjustSpeed(speed)`** and **`:AdjustWeight(weight, fadeTime)`**. A fade is 0.1 seconds, and a weight and a speed 1, if not given.
- **Properties:** `Animation`, `Length`, `IsPlaying`, `Speed`, `WeightCurrent` and `WeightTarget` are read; `TimePosition`, `Looped` and `Priority` can be set. What a script sets takes effect at the next step, or at the track's next method call.
- **Signals:** `Stopped` when a track stops playing, `Ended` when it has also faded out, `DidLoop` each time a looped track wraps round, `KeyframeReached(name)` when it passes a named keyframe.
- An `Animator` poses the joints under the instance its parent is in: the model that holds its `Humanoid` or `AnimationController`. Once it has loaded a track, a joint no track moves is put back to rest every step.
- **`PlaceWrightDev.DefaultRig()`** is temporary and for development: it gives a new default rig with no parent, so a script can show one that is no player's character.

## One step of animation

The runtime does this inside [a scheduler step](scheduler-and-luau.md#the-task-scheduler); a host calls nothing for it.

1. Before `PreSimulation`: every `Animator` that has loaded a track takes what scripts set on its tracks, advances by the step's length, writes each track's state to its instance and each joint's pose to its `Transform`, and fires the tracks' signals.
2. `PreSimulation` and `Stepped` fire.
3. The host's simulation runs: the character controller and physics move the root parts.
4. `assemble` places every jointed part from its root.
5. `PostSimulation` and `Heartbeat` fire.

Animation comes before the simulation as on Roblox, whose documentation has a script write `Transform` in `Stepped` to pose a joint over an animation. That works here in immediate mode. A script that waits on `Heartbeat` sees the parts where this step put them; one that waits with `task.wait` is resumed before the step's animation.
