# The rig and animation

Part of the [headless core design](../core-design.md): the rig and clip formats, joints, bundled content and playback. Every member and what is built of it is in the [feature detail](../features/animation.md).

`placewright-rig` holds the rig and clip formats, the joints, animation playback and inverse kinematics. It reads text from memory and knows nothing of files or scripts. The script crate puts the playback behind `Animator` and `AnimationTrack`.

## The rig format

A rig is text: one line for each part and each joint. The first line is `placewright-rig 1`; `#` starts a comment.

```text
name DefaultRig
root HumanoidRootPart
hip-height 2
[kind R15 | R6]
[joints-in child | parent]
part <Name> size <x y z> at <x y z> color <r g b> [transparency <t>] [shape head | bevel]
joint <Name> <parent part> <child part> at <x y z> [turn <x y z>]
image <Name> <part> <face> <content name>
```

- Positions are studs in the rest pose: upright on Y = 0, centred on the origin, facing -Z. A part's `at` is its centre; a joint's `at` is where it turns. Colours are 0 to 255. No part is turned in the rest pose.
- A joint's `C0` is its pivot seen from the parent part's centre, and its `C1` the pivot seen from the child's. Neither turns anything unless the joint has a `turn`, in degrees as `CFrame.Angles` takes them, which both then have. An R6 body's joints are turned, and its animations are made for that.
- `kind` is the `Humanoid`'s `RigType`, R15 if not given, and `joints-in` whether a joint is inside its child part or its parent.
- `shape head` draws a part as a head and `shape bevel` as a block with bevelled edges; see [the scene](rendering.md#the-scene). An `image` is a decal on one face of a part: `Right`, `Top`, `Back`, `Left`, `Bottom` or `Front`.
- The joints must make one tree from the root that reaches every part, each joint after the one that holds its parent. A file that does not is refused, with the line of a mistake where there is one.
- It is our own format because a rig of simple shapes needs no mesh format: text is written by hand, shows in a diff, and needs no dependency.

`Rig::parse(&str)` reads one. `Rig::build(&mut DataModel)` makes it in the tree and returns a `Model` with no parent:

- a `Part` of `SmoothPlastic` for each part, named as the file names it, at its rest place, with `CanCollide` true for the head and the torso and false for the rest, and smooth top and bottom faces. **Proposed:** none is `Massless`, so a character weighs what its parts do;
- a `SpecialMesh` named `Mesh` inside each part with a shape, its `MeshType` `Head` or `Torso`;
- a `Decal` for each image, inside its part, with `Face` and `TextureContent`;
- a `Motor6D` for each joint, inside its child part or, if the rig says so, its parent, with `Part0`, `Part1`, `C0` and `C1`;
- a `Humanoid` with the rig's `HipHeight` and `RigType`, holding an `Animator`;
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
authored-hip-height 2.191
at <seconds> [<easing>]
  <Part> [rot <x y z>] [pos <x y z>]
```

- Each `at` starts a keyframe; the lines after it pose joints at that time. A joint is named by the part it moves, its `Part1`, as Roblox matches a joint to an animation.
- `rot` is degrees, turned as `CFrame.Angles(x, y, z)`; `pos` is studs. Together they are the joint's `Transform`.
- A keyframe's easing shapes the way from it to the joint's next keyframe; it is linear if not given. It is `linear`, `constant`, or `cubic`, `elastic` or `bounce` with `-in`, `-out` or `-in-out`, named as `TweenService` names its curves. `constant` holds, then jumps.
- A joint a keyframe leaves out is not keyed there. Before its first keyframe and after its last, a joint holds that pose. A joint the clip never names is not moved by it.
- `priority` is an item of `AnimationPriority`. `authored-speed` is the speed in studs per second at which the clip's feet do not slide, and `authored-hip-height` the `HipHeight` of the rig it was made on; see [the hip height](#the-hip-height).
- Between two keyframes the move is a straight line and the turn the shortest one, at a steady rate before easing.

`Clip::parse(&str)` reads one; `Clip::sample(part, time)` gives a joint's pose. A clip also holds markers, each a time, a name and, for a marker that is not a named keyframe, a value; numbers a face is moved by; and, for a joint, curves in place of keys. Only [animations made of instances](#animations-made-of-instances) have them: the text is for our own clips and has no way to write one.

## Bundled content

Two rigs and 36 clips are compiled into the rig crate from `assets/`, and `placewright_rig::bundled` gives them parsed. Each has a content name of our own:

| Content name | File | Length | Loops | Priority |
|---|---|---|---|---|
| `placewright://rigs/default` | `assets/rigs/default.rig` | | | |
| `placewright://animations/idle` | `assets/animations/idle.anim` | 3 | Yes | Idle |
| `placewright://animations/walk` | `assets/animations/walk.anim` | 0.5 | Yes | Movement |
| `placewright://animations/jump` | `assets/animations/jump.anim` | 0.3 | No | Action |
| `placewright://animations/fall` | `assets/animations/fall.anim` | 0.6 | Yes | Action |
| `placewright://animations/swim` | `assets/animations/swim.anim` | 1 | Yes | Movement |
| `placewright://animations/swimidle` | `assets/animations/swimidle.anim` | 3 | Yes | Movement |
| `placewright://animations/climb` | `assets/animations/climb.anim` | 0.6 | Yes | Movement |
| `placewright://animations/sit` | `assets/animations/sit.anim` | 3 | Yes | Movement |
| `placewright://animations/toolnone` | `assets/animations/toolnone.anim` | 1 | Yes | Action |
| `placewright://animations/toolslash` | `assets/animations/toolslash.anim` | 0.45 | No | Action2 |
| `placewright://animations/toollunge` | `assets/animations/toollunge.anim` | 0.6 | No | Action2 |
| `placewright://animations/wave` | `assets/animations/wave.anim` | 1.9 | No | Action |
| `placewright://animations/point` | `assets/animations/point.anim` | 1.6 | No | Action |
| `placewright://animations/dance` | `assets/animations/dance.anim` | 1.6 | Yes | Action |
| `placewright://animations/dance2` | `assets/animations/dance2.anim` | 2 | Yes | Action |
| `placewright://animations/dance3` | `assets/animations/dance3.anim` | 1.2 | Yes | Action |
| `placewright://animations/laugh` | `assets/animations/laugh.anim` | 2.4 | No | Action |
| `placewright://animations/cheer` | `assets/animations/cheer.anim` | 2 | No | Action |

`assets/rigs/classic.rig` is a plain R6 body of our own, for `Players:CreateHumanoidModelFromDescription` asked for one. Each clip has a form for such a body, `placewright://animations/classic/<name>` in `assets/animations/classic`, with the same length, loop and priority. `assets/source/make_classic.rs` makes them from ours for the default rig: a stiff limb points the way the bent one goes from its top to its end, and the body rises or sinks until the lower foot is on the ground.

An `Animation` whose `AnimationId` is one of these names loads that clip. So does one that names a default animation of Roblox's by its id: `bundled::replacement` gives ours that does the same, for the R15 ids and for those of the older R6 character, so that no game asks for Roblox's own and the packager never packs one. [The default animation script](client-scripts.md#the-animation-script) plays them all, from `classic/` for an R6 character, and sets [the priority](client-scripts.md#the-animation-script) of each itself.

`Runtime::add_animation(name, Clip)` makes another clip loadable under another name. An asset id is matched however Roblox's documentation writes it: `rbxassetid://123` and an `asset` address with `id=123` on any `roblox.com` host, in any case and with `http` or `https`, are one name. `placewright_core::value::asset` holds the rule, and sounds use it too. The [pack](../packs.md) holds the rig and the clips under these names; a client loads the clips from it before its scripts start and adds each with `add_animation`, so the compiled ones play only if the pack's cannot be had. Nothing reads the rig's content name yet.

## A game's own animations

A game's animations come from its pack by asset id, on the server and on clients in the same way.

- **What a file may hold.** A model file, binary or XML, with a `KeyframeSequence`, a `CurveAnimation` or an `AnimationGraphDefinition` in it; the first, in file order, is the one read. A file that holds an `Animation` instead stands for the animation it names. `placewright_place::read_animation(bytes)` gives its clip, and `read_animation_file` its instances and what the clip leaves out as well.
- **Into the pack.** `placewright_place::pack_animation(bytes)` writes the animation's clip as bytes (`placewright_rig::pack_clip`), and behind it its instances alone, as the frames a [baked place](../packs.md#kinds-and-sides) is made of, because the client reads no model file. An `AnimationGraphDefinition` is its instances alone. A side that plays an animation reads the clip and makes no instances, of which a long one has thousands; they are made when a script asks for them. **Proposed.** The [packager](../packager.md#the-files) does it for each file it is given, and a player or server on a bare place for each file in the `assets` folder beside it.
- **Out of it.** `placewright_simulation::animations::AnimationFeed` holds a loader over the pack. The runtime notes each id something names for the first time, the feed asks the pack for it, and `Runtime::animation_loaded` gives it back or says why not. The game server runs it each turn and the client each frame. Reading one takes milliseconds and a game may name fifty at once, so a client reads one a frame, and more only while `ANIMATIONS_A_FRAME` (2 ms) has not passed; the rest wait, in the order they came. A client whose host gives it a `Runner` reads them on that instead (`AnimationFeed::with_runner`), and takes each once it is read.
- **Meanwhile** a track of it can be played, and stands at its start with a `Length` of 0. It goes on when the animation comes, as on Roblox while an animation loads. An id the pack lacks warns once and its tracks stay empty.
- **`KeyframeSequenceProvider` and `AnimationClipProvider`** give an animation a script built an id, for the side that registered it alone, and make new instances of any animation the library has.

## Animations made of instances

`placewright_rig::read_clip(model, id)` turns a `KeyframeSequence` or a `CurveAnimation` in a tree into a clip, whether it came from a file or a script built it.

**A `KeyframeSequence`:**

- Its `Name`, `Loop`, `Priority` and `AuthoredHipHeight` become the clip's; its length is the time of its last `Keyframe`, as the [`KeyframeSequence` reference](https://create.roblox.com/docs/reference/engine/classes/KeyframeSequence) states. Keyframes are sorted by `Time`.
- Every `Pose` under a keyframe, however deep, keys the joint whose `Part1` has the pose's name, at the keyframe's time, with its `CFrame` as the joint's `Transform` ([`Pose`](https://create.roblox.com/docs/reference/engine/classes/Pose)). The nesting follows the rig's joints and adds nothing. A pose with a `Weight` of 0 keys nothing: Studio saves one for the root part and for a joint that is not keyed at that time, to hold the poses under it. A joint posed twice in one keyframe keeps the first.
- A pose's `EasingStyle` and `EasingDirection` shape the way to the joint's next key. `PoseEasingDirection` names `In` and `Out` the other way round from `TweenService` ([`PoseEasingDirection`](https://create.roblox.com/docs/reference/engine/enums/PoseEasingDirection)), so a pose's `Out` is a clip's `-in` curve. `Cubic` and `CubicV2` are both cubic. `Constant` holds whatever the direction.
- A keyframe not named `Keyframe` becomes a marker with its name, and a `KeyframeMarker` a marker with its name and `Value`.
- A `NumberPose` keys the property of the character's `FaceControls` that has its name.
- `AnimationRigData` and any class not named here are left out. Poses that name nothing the rig has are kept in the clip and move nothing.

**A `CurveAnimation`:** folders named for the parts or bones, nested as the rig is, each with a `Position` that is a `Vector3Curve` and a `Rotation` that is an `EulerRotationCurve` or a `RotationCurve`; a `FloatCurve` in a face's folder drives that control; a `MarkerCurve` gives markers.

- A curve's keys are in its `ValuesAndTimes` bytes, as files hold them, with times in 2400ths of a second. `placewright_rig::curve` reads and writes them, from the layout public community documentation of the file format gives.
- A key's `Interpolation` shapes the way to the next key: constant, linear, or cubic, a Hermite curve through the two values with the tangents the keys give; a tangent not given is 0. A turn between two `RotationCurve` keys is the shortest one, eased by the same curve.
- An `EulerRotationCurve` is turned in its `RotationOrder`. An axis with no key is 0.

The default R15 animations of Roblox's avatar play on the default rig: the 15 joints are matched by name. A test reads each from the folder `PLACEWRIGHT_ROBLOX_ANIMATIONS` names, when it names one, plays it for its length, and checks that every joint stays attached, no value is lost, looped ones loop and the others stop. The files are never in the repo and are kept for that test only; [the decision log](../../history/decisions.md) has the rule.

## Playback

`placewright_rig::Animator` plays clips for one rig. It touches neither the tree nor a clock: the caller advances it and takes the pose.

- `load(clip)` makes a track. A track has a time, a speed, a weight, the weight it is fading towards, and its own `looped` and `priority`, which start as the clip's.
- `play(track, fade, weight, speed)` fades the weight to `weight` over `fade` seconds. The track starts from the beginning, or from the end at a negative speed, whether or not it was playing.
- `stop(track, fade)` fades the weight to zero. The track is no longer playing at once, and goes on moving joints until its weight is zero.
- `advance(dt)` moves every track on and reports `DidLoop`, `Stopped`, `Ended`, and `Reached` for each marker a playing track passes, after the time it was at and up to the time it reaches, and one at the time it starts from. A looped track wraps round. A track that does not loop holds its last pose and stops itself with a fade of 0.1 seconds, which starts at the next call.
- `pose()` gives each joint its mixed pose. For one joint, the tracks of the highest priority that move it are mixed by their weights. If those weights add up to less than one, what is left goes to the next priority down in the same way, and what is left at the bottom to the rest pose. Weights that add up to more than one are shares of the whole.
- A looped track of a single keyframe holds that pose, and never loops.
- Priorities run `Core`, `Idle`, `Movement`, `Action`, `Action2`, `Action3`, `Action4`, lowest first.

### The hip height

**Proposed:** unless `Workspace.Retargeting` is `Disabled`, a clip's moves, not its turns, are multiplied by the character's `HipHeight` over the clip's authored one, when the rig's holder is an R15 `Humanoid` and both are more than 0. So a crouch made on a tall character takes a short one down by as large a part of its height. `KeyframeSequence.AuthoredHipHeight` is documented as the height the animation was made for and not how it is used. An authored height of 1.35, which the reference calls the standard character's, is read as 2, which is what Studio now writes for one.

## Rigs that descriptions describe

`placewright_rig::description` reads the `HumanoidRigDescription` and the `DigitsRigDescription`s anywhere under a rig. The public pages say that a rig with them plays any R15 animation and that each joint's `TposeAdjustment` brings it to the T-pose, and not how. So all of this section is **Proposed**.

**Fitting an animation.** `retarget` takes the pose the tracks mixed and gives the rig's own, just before it is applied.

- Both rigs are thought of in a T-pose, where their limbs point the same ways. What is carried over is how each limb turns from there against the one it hangs from, about the axes of the root part. So the axes of a rig's joints, and bones between them that no description names, do not matter.
- An R15 rig is in a T-pose with its arms raised by a quarter turn. The other's `TposeAdjustment` is the `Transform` its joint has in one.
- A joint is matched as `Root` to `LowerTorso`, `Waist` to `UpperTorso`, `Neck` to `Head`, `LeftShoulder` to `LeftUpperArm` and so on. `Spine`, `Chest`, `HeadBase`, the clavicles and the toes go by their own names, and a finger's as `LeftHandIndex1` or `LeftIndex1`.
- A joint the animation leaves is left. One that R15 rigs have not is held in the T-pose while the nearest that they have is moved.
- A pose with the rig's own name for a joint, when no R15 part has it, was made for this rig and is used as it is.
- A rig whose joints have the usual names and no `TposeAdjustment` is posed as if it had no description.
- `ApplyJointVelocities` knows the joints by the names in the animation alone.

**Fingers.** The three bones and the line from the knuckle to the tip are a figure with its corners on a circle, and Ptolemy's theorem gives its angles from that line's length, which is `X` of the control times the finger's. The knuckle bends to the palm by its angle in the figure, 90 degrees at most, then points aside about the vertical of the T-pose by `Y` and twists about the finger by `Z`. The last bone is taken to be as long as the one before it. A finger nothing has moved gives 1, 0, 0. `SetFingerTip` looks for the control that brings the tip nearest.

## Animation graphs

`placewright_rig::graph` plays them. `read_graph` turns an `AnimationGraphDefinition` into a `Graph`, which never changes, and a `GraphPlay` is one track's playing of it. The rig crate has no Luau: the script crate works out the value of each expression before a step, in `playback/animation/formulas.rs`, with nothing in reach but the parameters and a few libraries, and with no loops, so that every one ends.

**How a graph is stored**, from the public pages on the classes and the editor:

- A node is an `AnimationNodeDefinition`, and its properties are its attributes.
- An `ObjectValue` in a node that points at another node is the input of that name; its attributes are that input's properties.
- An `ObjectValue` that points at an `AnimationValueOutputDefinition` drives the property of its name by an expression.
- The parameters are the attributes of the graph.

**Proposed**, because the public pages do not say:

- An `ObjectValue` that points at any other instance ties its property to the parameter of that instance's name. Whatever is in a state machine and has a `To` is a transition.
- `InputPinData` is a version, a count, and each name after its length. A list of pins in another form is read as the pins its node type starts with.
- A blend on a plane goes by gradient bands: an input counts fully where it stands and less towards every other. With `InputMode` by direction, a turn counts twice what a distance does.
- A control of a face is blended as a joint is, and a `Mask` that does not name it takes it with `Head`.
- A transition with no duration of its own takes 0.15 seconds.
- An input that is selected starts again. One that is left in the middle of a blend holds the pose it had.
- A `PrioritySelect` none of whose conditions holds stays as it is, and its interrupt rule keeps it only from an input higher up.
- Choices are made at the start of a step, from where the last one ended.
- A graph's track ends only when it is stopped, and `Looped` does nothing to it. Its `Length` is what the graph is at its start with the parameters it starts with, its `TimePosition` is the time since `Play`, and setting that moves nothing.

## Inverse kinematics

`placewright_rig::ik::Controls::step` solves every enabled `IKControl` once the tracks have written their poses, and writes what it finds over them as the joints' `Transform`s. It keeps only what a smoothed target needs from step to step. A tree with no `IKControl` costs one look at a count; which joint moves what is found once for each rig and again when something under it changes.

- **The chain** is the joints from the one that moves `ChainRoot` to the one that moves `EndEffector`. A `ChainRoot` that the effector does not hang from has the chain go up to the rig's first joint. A node is a joint's own frame, turned as what it moves is.
- **The goal** is the place of the last joint at which `effector * EndEffectorOffset = Target * Offset`. `Rotation` keeps the effector's place, and `LookAt` turns the effector's -Z to the target, each joint taking an equal share.
- **`Position`** brings the last joint to where it would have to be were the effector turned as it was before the solve, and keeps the joint's turn on the one before it. So the effector ends off its target by as much as the solve turned it, times how far it is from its last joint: a hand or a foot about 0.1 to 0.3 studs while an animation plays, and several studs with a long `EndEffectorOffset`. With no animation to put the limb back it comes nearer with each step. Studio does this to the same numbers; `Transform` lands exactly.
- **`Weight`** moves the goal from where the animation has the effector to the target, straight and by the shortest turn. Under 0 counts as 0 and over 1 as 1.
- **`SmoothTime`** has the goal followed by a critically damped spring of rate `2 / SmoothTime`, seen from what the chain hangs from, so a rig that moves is not behind itself. The first time a control is solved the spring begins at the joint above the chain, as in Studio, so a limb comes out of the body; with no joint above, and for a control that has been off, it begins at the animated pose. A `Target` that goes and comes back does not begin it again.
- **`Priority`**: the lower is solved first, so the higher has the last word. Of two that are equal the later in the tree has it.
- **Without limits** (`solver.rs`) a chain of any length goes by FABRIK from the animated pose: from the end back to the root and out again, each bone turned by the shortest arc every time, for at most 10 rounds or until it is within 0.001 studs. So a knee or an elbow bends to the side of the line from root to end that the animation has it on, whatever the limb is named, and a knee can bend backwards. A chain in one line with its goal stays straight, even with a `Pole`. Studio's joints were the same to 0.005 studs in every pose compared.
- **`Pole`** then turns the whole chain about the line from root to end.
- **Limits** (`limit.rs`) are a `HingeConstraint`'s angles, about X, and a `BallSocketConstraint`'s cone and twist, between the two parts a joint joins. A chain with any is first turned to face its goal, then goes by FABRIK with each joint held to its limit in every half round, and then has each joint turned once more from the last to the first. One that is dead straight is bent a little first, to the side its limits leave more room. A constraint that is not `Enabled` is no limit, and `IKControlConstraintSupport` `Disabled` has none read.
- **A standard R15 character has limits**, so its knees bend forwards and its elbows as an arm does. On Roblox its joints are `AnimationConstraint`s with a `BallSocketConstraint` beside each. Here they are `Motor6D`s with a hidden mark, which crosses to every side and goes with a clone; the angles are a table in `limit.rs`, and no instance is added for a script or the physics to find. A constraint on the same joint counts in place of the table.
- **Which joints have them** is where Studio was seen to make them (`appearance/limits.rs` in the players crate):

  | Character | Limits |
  |---|---|
  | A player's own, or a model made from a `HumanoidDescription`, whatever body parts it wears | Yes |
  | A rig of `Motor6D`s that a game brings, a `StarterCharacter` included | None but what constraints in it say |
  | The same after `ApplyDescription`, or the one joint at a part that `ReplaceBodyPartR15` changed | Yes |
  | A rig of `AnimationConstraint`s, as it comes into `Workspace` | Yes, and a `LeftKneeBallSocket` or the like in it goes back to the standard angles. What a script sets later stays |
  | The same with no `BodyHeightScale` or the like in its `Humanoid`, or with `AutomaticScalingEnabled` off | None but what constraints in it say |
  | Joints that `BuildRigFromAttachments` made | Yes |
  | Any, where `StarterPlayer.AvatarJointUpgrade` is `Disabled` | None: Roblox builds the older `Motor6D`s |
  | An R6 body | None |

  Each needs both parts to have the joint's rig attachment.
- **What is missing or not finite** has the control do nothing. It never leaves a joint with a number that is none.
- With no animation playing, a pose a control gave stays once the control is gone, as on Roblox, and a `Weight` under 1 gets to the target over some steps.

`crates/rig/tests/all/ik.rs` holds the solver to numbers read from Studio. What was not seen there, and where ours differs by choice, is in [what to verify](to-verify.md).

## The script API of animation

The [feature detail](../features/animation.md) lists every member. What its lines do not say:

- **`LoadAnimation`** gives a new `AnimationTrack`, an instance with no parent. An id there is no animation of warns and gives a track of length 0. Nil raises `Argument 1 missing or nil`; an instance that is not an `Animation` raises `Unable to cast Instance to Animation`; an `Animator` that is not in the game raises an error. On a `Humanoid` or an `AnimationController` it uses the `Animator` there, and makes one if there is none.
- **A fade** is 0.1 seconds, and a weight and a speed 1, if not given. What a script sets on a property takes effect at the next step, or at the track's next method call.
- **An `Animator` poses** the joints, `AnimationConstraint`s and bones under the instance its parent is in: the model that holds its `Humanoid` or `AnimationController`. A joint no track moves is left as it is, for a script to pose; one a track has just let go is put back to rest.
- **A track lives** while it plays, fades or a script holds it. One nobody can play again is let go.
- **A script that is stopped** hears no more of its tracks' markers and signals. The tracks go on, since they are the `Animator`'s.
- **`ApplyJointVelocities`** gives the parts of a joint that has been disabled the speed the animation moved them at, so that a character that comes apart goes on as it was going.
- **`PlaceWrightDev.DefaultRig()`** is temporary and for development: it gives a new default rig with no parent, so a script can show one that is no player's character.

## What the other sides see

A joint's `Transform` is never sent: each side poses its own rigs from the tracks that play.

- A client reports the tracks it plays on its own character, and the server's copy plays the same. A track is reported by the id it was loaded by, whatever its `Animation` names since.
- The server tells each client what plays on every `Animator`, a player's character's or any other's, when more changes than time passing: what it is told of a character by the client that owns it goes to the others, and what the server itself plays there goes to all.
- `AnimationPlayed`, the markers and the tracks' other signals fire on each side as its copy plays. A script on another side that stops such a track stops its own copy, until the next report.
- A track of a graph is sent with its parameters, up to 64 of them. What its nodes have chosen is not sent.
- While something plays on a rig, where its joints hold its parts is not sent either: each side places them from the root. That holds for a character that is no player's too, whichever side simulates it: the client that walks it tells where its root is, the others see the root a tenth of a second ago, and every side poses the limbs from what the server plays.
- An `IKControl` and its properties cross as any instance, and each side solves its own copy: one whose target a client does not have poses nothing there, and one a client made is seen by that client alone. Where the joints hold the parts of a rig that one poses is not sent.
- A track of an animation a script registered is not reported, as its id means nothing on another side.

## One step of animation

The runtime does this inside [a scheduler step](scheduler-and-luau.md#the-task-scheduler); a host calls nothing for it.

1. `RunService.PreAnimation` fires. Then every `Animator` that has loaded a track takes what scripts set on its tracks, advances by the step's length, writes each track's state to its instance and each joint's pose to its `Transform`, and fires the tracks' signals. Then the `IKControl`s are [solved](#inverse-kinematics).
2. `PreSimulation` and `Stepped` fire.
3. The host's simulation runs: the character controller and physics move the root parts.
4. `assemble` places every jointed part from its root.
5. `PostSimulation` and `Heartbeat` fire.

Animation comes before the simulation as on Roblox, whose documentation has a script write `Transform` in `Stepped` to pose a joint over an animation. That works here in immediate mode. A script that waits on `Heartbeat` sees the parts where this step put them; one that waits with `task.wait` is resumed before the step's animation.
