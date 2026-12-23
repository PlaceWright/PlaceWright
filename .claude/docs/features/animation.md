# Animation

The detail of the Animation row of the [feature list](index.md). How it is built is in [the rig and animation design](../design/rig-and-animation.md).

Each line is Built, Partial or Not built, as in the feature list. A line marked Platform needs the platform's own services, which a game of its own does not have.

## Where animation runs

| Feature | Status | Note |
|---|---|---|
| `Animator` under a `Humanoid` or an `AnimationController` | Built | It must be in the game to load an animation |
| `Motor6D.Transform`, `Bone.Transform` | Built | A joint is matched by the name of its `Part1`, a bone by its own |
| `AnimationConstraint.Transform` | Built | Matched by the part of its `Attachment1` |
| `FaceControls` | Partial | `NumberPose`s and the face's curves set its properties; nothing draws a face that moves |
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
| `Animator.EvaluationThrottled`, `RootMotion`, `RootMotionWeight` | Partial | Read as never throttled and no root motion |
| `Animator:RegisterEvaluationParallelCallback` | Not built | Needs parallel Luau |
| `Animation.AnimationId` | Built | See [ids](#animations-by-id) |

## AnimationTrack

| Member | Status | Note |
|---|---|---|
| `Play`, `Stop`, `AdjustSpeed`, `AdjustWeight` | Built | With fades |
| `Animation`, `Length`, `IsPlaying`, `Speed`, `WeightCurrent`, `WeightTarget` | Built | `Length` is 0 until the animation has come from the pack |
| `TimePosition`, `Looped`, `Priority` | Built | Every priority, `Core` to `Action4` |
| `Stopped`, `Ended`, `DidLoop`, `KeyframeReached` | Built | |
| `GetMarkerReachedSignal`, `GetTimeOfKeyframe` | Built | |
| `GetParameter`, `SetParameter`, `GetParameterDefaults` | Partial | A value set is kept and given back. There is no animation graph for it to drive |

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
| `ValueCurve`, `ValueCurveKey` | Not built | |
| `AnimationRigData` | Partial | Loads and is kept; its methods are not documented |
| Animation graphs (`AnimationNodeDefinition`) | Not built | A track of one is empty |

## Animations by id

| Feature | Status | Note |
|---|---|---|
| `rbxassetid://` and the web addresses | Built | From the game's pack, on the server and on clients: a `KeyframeSequence` or `CurveAnimation` in a model file, in a place or named by a script |
| A place played alone | Built | From the `assets` folder beside it |
| Roblox's default animations | Built | Each id is one of [our own](../design/rig-and-animation.md#bundled-content); Roblox's are never used. Those of an R6 character move nothing on it, as ours are for R15 |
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
| `Workspace.Retargeting` | Not built | |
