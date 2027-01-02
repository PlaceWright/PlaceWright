# Animation

The detail of the Animation row of the [feature list](index.md). How it is built is in [the rig and animation design](../design/rig-and-animation.md).

Each line is Built, Partial or Not built, as in the feature list. A line marked Platform needs the platform's own services, which a game of its own does not have.

## Where animation runs

| Feature | Status | Note |
|---|---|---|
| `Animator` under a `Humanoid` or an `AnimationController` | Built | It must be in the game to load an animation |
| `Motor6D.Transform`, `Bone.Transform` | Built | A joint is matched by the name of its `Part1`, a bone by its own |
| `AnimationConstraint.Transform` | Built | Matched by the part of its `Attachment1` |
| `FaceControls` | Partial | `NumberPose`s and the face's curves set its properties, and a head whose poses a script gave to an [`EditableMesh`](parts.md#editablemesh) moves with them. The poses in a mesh file are not read: no public description of them was made without reverse engineering |
| A track a client plays on its own character | Built | The server and every other client play it too |
| A track the server plays, on a player's character or any other rig | Built | Every client plays it, and one that joins later is told of it |
| A track a client plays on a rig that is not its character | Built | That client alone sees it |
| Markers, keyframe signals, `AnimationPlayed`, `Stopped`, `Ended`, `DidLoop` | Built | On every side that plays the track |
| The desktop player and the browser | Built | The same code |

## Animator, AnimationController and Humanoid

| Member | Status | Note |
|---|---|---|
| `LoadAnimation` | Built | On all three, and `Humanoid:loadAnimation` |
| `GetPlayingAnimationTracks` | Built | On all three. A track that fades out is still in it |
| `AnimationPlayed` | Built | On all three |
| `Animator:GetTrackByAnimationId` | Built | |
| `Animator:ApplyJointVelocities` | Built | For a `Motor6D` that has just been disabled |
| `Animator:StepAnimations` | Built | |
| `Animator.PreferLodEnabled` | Built | Kept; no track is ever throttled |
| `Animator.EvaluationThrottled` | Built | Always false, since no evaluation is skipped |
| `Animator.RootMotion`, `RootMotionWeight` | Partial | Read as no motion and 0. Roblox's staff say that root motion is not there yet, and no public page describes it |
| `Animator:RegisterEvaluationParallelCallback` | Not built | No public page says when it is called or with what |
| `Animation.AnimationId` | Built | See [ids](#animations-by-id) |

## AnimationTrack

| Member | Status | Note |
|---|---|---|
| `Play`, `Stop`, `AdjustSpeed`, `AdjustWeight` | Built | With fades |
| `Animation`, `Length`, `IsPlaying`, `Speed`, `WeightCurrent`, `WeightTarget` | Built | `Length` is 0 until the animation has come from the pack |
| `TimePosition`, `Looped`, `Priority` | Built | Every priority, `Core` to `Action4` |
| `Stopped`, `Ended`, `DidLoop`, `KeyframeReached` | Built | |
| `GetMarkerReachedSignal`, `GetTimeOfKeyframe` | Built | |
| `GetParameter`, `SetParameter`, `GetParameterDefaults` | Built | They drive an [animation graph](#animation-graphs), and reach every side that plays the track |

## Animations as instances

| Class | Status | Note |
|---|---|---|
| `KeyframeSequence` | Built | `Loop`, `Priority`, `AuthoredHipHeight`, `Length`, `AddKeyframe`, `GetKeyframes`, `RemoveKeyframe` |
| `Keyframe` | Built | `Time`, and the add, get and remove methods of poses and markers |
| `KeyframeMarker` | Built | `Name` and `Value` |
| `Pose`, `NumberPose` | Built | `CFrame` or `Value`, `Weight`, every `PoseEasingStyle` and `PoseEasingDirection`, and the sub-pose methods |
| `CurveAnimation` | Built | Nested folders of curves |
| `FloatCurve`, `RotationCurve` | Built | Every method, with `FloatCurveKey` and `RotationCurveKey`; constant, linear and cubic keys with tangents |
| `EulerRotationCurve`, `Vector3Curve` | Built | Every method and every `RotationOrder` |
| `MarkerCurve` | Built | Every method |
| `ValueCurve`, `ValueCurveKey` | Partial | Every method, for scripts. The bytes a file keeps its keys in are not documented, so one from a file has no keys, and its keys are not replicated. The public pages name nothing that one drives in an animation |
| `AnimationRigData` | Partial | Loads and is kept. Its reference page gives it no members, so what it holds of the rig an animation was made on is not read |
| `AnimationGraphDefinition` and its nodes | Built | See [animation graphs](#animation-graphs) |

## Animation graphs

An `AnimationGraphDefinition` plays through an `AnimationTrack` as any animation does, by asset id or registered by a script. How it is built is in [the design](../design/rig-and-animation.md#animation-graphs), which says what the public documentation leaves open.

| Node (`AnimationNodeType`) | Status | Note |
|---|---|---|
| `Clip` | Built | `AnimationId`, `PlayMode`, `Speed`, `Trim`, `TrimStart`, `TrimEnd`, `Reverse`. An `AnimationId` driven by a parameter is not read, and one that is itself a graph plays nothing |
| `Output` | Built | |
| `Add`, `Subtract`, `Over` | Built | With `Weight` |
| `Composite` | Built | Any number of inputs, each with `BlendMode` and `Weight` |
| `Mask` | Built | `Mask` and `Invert` |
| `Blend1D`, `Blend2D` | Built | `PhaseSync`, `Extrapolate`, `InputMode`; the exact weights of `Blend2D` are not documented |
| `Speed` | Built | |
| `Select` | Built | By name |
| `PrioritySelect` | Built | The first input whose condition holds |
| `Sequence`, `RandomSequence` | Built | `PlayCount`, `LoopCount`, `Weight`, `Seed` |
| `OneShot` | Built | `Trigger`, `Cancel`, and its blends in and out |
| `StateMachine` | Built | `EntryState`, transitions from a state or from any |

| Feature | Status | Note |
|---|---|---|
| Transitions | Built | Durations, curves, `WaitFor`, `When`, `Interruptible`, their triggers and each input's own overrides |
| Parameters | Built | The graph's attributes, driven by `SetParameter`. More than the 16 the pages advise still play |
| Expressions | Built | Luau over the parameters, with `math`, `Vector2`, `Vector3`, `Color3` and `CFrame`. No loops or functions |
| `AddInputPin`, `RemoveInputPin`, `GetOrderedInputPinNames`, `SetOrderedInputPinNames`, `InputPinsChanged` | Built | |
| Markers of the clips | Built | |
| Faces moved by a graph's clips | Built | Blended as joints are. A `Mask` takes a control by its own name, or else with `Head`. **Proposed** |
| The documented limits | Built | 256 nodes, 16 deep, 32 inputs of a `Blend2D`, 64 states, 8 transitions from each, 50 characters. A graph past one is refused with a warning |

## Animations by id

| Feature | Status | Note |
|---|---|---|
| `rbxassetid://` and the web addresses | Built | From the game's pack, on the server and on clients: a `KeyframeSequence`, a `CurveAnimation` or an animation graph in a model file, in a place or named by a script |
| A place played alone | Built | From the `assets` folder beside it |
| Roblox's default animations | Built | Each id is one of [our own](../design/rig-and-animation.md#bundled-content); Roblox's are never used. Those of an R6 character are ours for its six parts |
| `KeyframeSequenceProvider:RegisterKeyframeSequence`, `RegisterActiveKeyframeSequence` | Built | The id is for the side that made it |
| `AnimationClipProvider:RegisterAnimationClip`, `RegisterActiveAnimationClip` | Built | The same |
| `GetKeyframeSequenceAsync`, `GetAnimationClipAsync` | Built | For what the pack holds, what a script registered and our own |
| `GetAnimations`, `GetAnimationsAsync` | Platform | A user's inventory. They raise an error |
| `GetClipEvaluatorAsync`, animations made from video or for images | Platform | |

## Blending

| Feature | Status | Note |
|---|---|---|
| Priority, then weight, for each joint | Built | |
| Fades in and out | Built | |
| A joint no track moves | Built | Left for scripts to pose |
| `AuthoredHipHeight` | Built | On an R15 `Humanoid`, moves are scaled to its `HipHeight`. **Proposed** |
| `Workspace.Retargeting` | Built | `Disabled` plays moves as they were made; `Default` and `Enabled` fit them to the `HipHeight`, as above. No more of what it does is documented |
| An R15 animation on a rig that a `HumanoidRigDescription` or `DigitsRigDescription` describes | Built | By the joints it names and their T-pose. How is [ours](../design/rig-and-animation.md#rigs-that-descriptions-describe). **Proposed** |
| An animation made on another rig than an R15 one, on a third | Not built | What its rig was is in its `AnimationRigData` |

## Rig descriptions

| Member | Status | Note |
|---|---|---|
| `HumanoidRigDescription`: each joint and its `TposeAdjustment` | Built | |
| `GetJointFromName`, `GetJointNames`, `GetR15JointNames`, `GetR6JointNames` | Built | |
| Each joint's `RangeMin`, `RangeMax` and `Size`, and `OriginOffset` | Partial | Kept. The pages do not say what they do to an animation |
| `DigitsRigDescription`: `Side`, each joint and its `TposeAdjustment` | Built | |
| `SetFingerControl`, `GetFingerControl` | Built | The angles are ours, from the theorem the reference names |
| `SetFingerTip` | Built | As near as the finger comes |
| `GetFingerTip` | Built | Always `Vector3.zero`, as the reference says |
| Each finger's `Range` and `Size` | Partial | Kept. What the solver does with them is not documented |

## `IKControl`

How it is solved is in [the design](../design/rig-and-animation.md#inverse-kinematics), and [a place](../ik-place.md) shows each line.

| Feature | Status | Note |
|---|---|---|
| Under a `Humanoid`, an `AnimationController`, their `Animator` or the rig's `Model` | Built | The rig needs an `Animator`, and to be in the world |
| `Type`: `Transform`, `Position`, `Rotation`, `LookAt` | Built | |
| `ChainRoot`, `EndEffector` | Built | A part, a `Bone`, an `Attachment`, a joint, or what is welded to a limb, such as a held tool |
| `Target`, `Pole` | Built | A part, an `Attachment`, a `Bone` or a joint. A `Model` is no target, as on Roblox |
| `Offset`, `EndEffectorOffset` | Built | |
| `Enabled`, `Weight`, `SmoothTime`, `Priority` | Built | |
| `GetChainCount`, `GetChainLength`, `GetNodeLocalCFrame`, `GetNodeWorldCFrame` | Built | |
| `GetRawFinalTarget`, `GetSmoothedFinalTarget` | Built | |
| `Solve` | Platform only | Refused to a game's scripts, as on Roblox |
| `Motor6D`s, `AnimationConstraint`s and `Bone`s as joints | Built | |
| `HingeConstraint` and `BallSocketConstraint` as limits, `Workspace.IKControlConstraintSupport` | Partial | Bends to the same side as on Roblox, but the pose is not exactly the same. A standard R15 character has Roblox's limits with any body parts, but they are not instances |
| Seen on every side | Built | The control crosses, and each side solves its own copy |

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `AnimationClip`, `PoseBase` | Built | What animations and poses are, for `IsA` |
| `CompositeValueCurve` | Built | `CurveType`, `GetComponentCurves`, which makes the curves that are not there, and `GetValueAtTime`. Like a `ValueCurve`, it drives nothing in an animation |
| `AnimationNodeDefinition`, `AnimationValueNodeDefinition`, `AnimationValueOutputDefinition` | Built | The nodes of a [graph](#animation-graphs) |
| `StateMachineTransitionDefinition`, `AnimationNode` | Not built | On no public page. The transitions of a graph are read from its nodes |
| `AnimationPlayer`, and the animated images of `AnimationClipProvider` | Not built | Plays an animated image |
| `AnimationTrack`: `GetTargetInstance`, `SetTargetInstance`, `GetTargetNames` | Not built | On no public page |
