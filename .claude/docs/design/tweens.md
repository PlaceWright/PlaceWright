# Tweens

Part of the [headless core design](../core-design.md): the easing curves, `TweenService` and its tweens, and the older tween methods of a `GuiObject`.

The shapes, names and rules are those of the public documentation of [`TweenService`](https://create.roblox.com/docs/reference/engine/classes/TweenService) and [`TweenBase`](https://create.roblox.com/docs/reference/engine/classes/TweenBase). What that leaves open is marked **Proposed** and listed in [to verify](to-verify.md).

## Curves

`placewright_core::easing::ease(style, direction, t)` gives how far along the way a thing is when `t` of the time has passed. It is pure, holds `t` to 0 to 1, and is exact at both ends. Tweens, `TweenService:GetValue` and [animation clips](rig-and-animation.md) share it.

- Each style is one curve, written as `In`. `Out` is `In` backwards from the end; `InOut` is half of `In` and then half of `Out`.
- **Proposed:** `Back` goes a tenth past the end, `Elastic` swings with a period of 0.3 of the time, and `Exponential` is `2^(10(t - 1))`, so it jumps by a thousandth at its flat end.
- `Bezier` and `Spring` are items of the enum that tweens refuse; `EasingStyle::from_number` gives none for them.

`placewright_core::tween` holds the rest of the arithmetic: `TweenInfo` with `length()`, `alpha(position)` and `last_alpha()`, `interpolate(from, goal, alpha)` and `can_tween(value)`.

| Type | Between two values |
|---|---|
| number, `Vector2`, `Vector3`, `Color3`, `Rect` | A straight line for each number |
| `UDim`, `UDim2` | The same, with offsets rounded to whole pixels |
| `CFrame` | `CFrame:Lerp` |
| boolean, enum item | **Proposed:** the start until halfway along the curve, then the goal |

`Vector2int16` is on the documented list and is not built, because no property scripts can set has that type.

## When a tween moves

A tween moves once a step, with simulated time, right after the time has moved on and before any waiting thread is resumed: `StepHost::time_advanced`. So it is deterministic, runs on a server as on a client, and needs no frame. It ends by the rule that makes a wait due (`Scheduler::has_reached`), so a thread that waited as long as the tween takes finds it at its goal in the same step.

Each value goes through the tree's `set`, so change signals fire and a server's tween reaches its clients as property changes. The last step gives the goal itself, or the start of a tween that reverses, not a value computed near it. **Proposed:** the goals of one tween are set in the order of their names.

## A tween's life

| Call | From | Does |
|---|---|---|
| `Play` | `Begin`, `Completed`, `Cancelled` | Starts from where the properties are, for the full length. `Delayed` first if there is a delay |
| `Play` | `Paused` | Goes on from where it was |
| `Play` | `Delayed`, `Playing` | Nothing |
| `Pause` | `Playing` | `Paused`. In any other state nothing |
| `Cancel` | `Delayed`, `Playing`, `Paused` | `Cancelled`, and `Completed` fires. The properties stay where they are |

- The delay comes once, before the first run, and not before each repeat. The start values are read when the delay is over. **Proposed** for both.
- When a tween starts to move it cancels every playing tween that moves a property of the same name on the same instance. The older one stops altogether, its other properties too. **Proposed:** a tween still in its delay cancels nothing yet, and a paused one is left alone.
- **Proposed:** a tween of no length ends in the next step.
- `RepeatCount` below zero never ends. A run of a tween that reverses is there and back, twice `Time`.
- When the tweened instance is destroyed the tween is cancelled in the next step; when the `Tween` itself is destroyed it stops. **Proposed** for both.
- A tween nobody can play again, because no script holds its `Tween` and it does not move, is forgotten: each time the number of tweens has doubled they are looked through. The `Tween` instance stays in the tree, as [every instance does](known-gaps.md).

`Create` checks each goal at once. The words are the ones Studio is commonly reported to give; **Proposed** until compared:

| Goal | Error |
|---|---|
| Not a property | `TweenService:Create no property named 'X' for object 'Y'` |
| Of another type | `TweenService:Create property named 'X' cannot be tweened due to type mismatch (property is a 'number', but given type is 'Vector2')` |
| Of a type that has no between | `TweenService:Create property named 'X' on object 'Y' is not a data type that can be tweened` |
| Read-only | `TweenService:Create property named 'X' on object 'Y' is read only` |

## The older methods of a GuiObject

`TweenPosition(endPosition, direction, style, time, override, callback)`, `TweenSize` and `TweenSizeAndPosition(endSize, endPosition, ..)` are the same tween with no `Tween` for it. They return whether it plays: with `override` false it does not while any tween acts on the object. With it true, only tweens of the same properties are cancelled (**Proposed**). The callback runs at a resumption point, in its own thread, with `Enum.TweenStatus.Completed` or `Canceled`.

## From Rust

Inside the script crate, `tween::start(shared, target, info, goals, done)` plays a tween with no script, `done` being told at the end whether it got there, and `tween::is_tweening(shared, target)` says whether one acts on an instance.

## SmoothDamp

`SmoothDamp(current, target, velocity, smoothTime, maxSpeed, dt)` gives the next value and the next velocity of a value drawn to its target as by a critically damped spring. The step is in `core/src/motion/damp.rs`: the formula published in "Game Programming Gems 4", which gives Studio's numbers.

- It takes numbers, `Vector2`, `Vector3` and `CFrame`. `maxSpeed` bounds the length of a vector and not each axis; its sign does not matter.
- A `smoothTime` under 0.0001 seconds is there at once, with no velocity left. A `dt` of zero or less changes nothing. A step that would pass the target stops on it.
- A `CFrame` turns about one axis, the turn from the target to it. Its velocity is a `CFrame` too, whose position is that of the position and whose first row of the rotation is the turn in radians a second about the world's axes.
- **Proposed:** with no `dt` it is the length of the step or frame that runs.
