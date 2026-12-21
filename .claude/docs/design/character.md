# The character

Part of the [headless core design](../core-design.md): what a character is and how the controller moves it.

`placewright-character` has two modules, kept apart because they end up on different sides of the wire:

- `build` makes a character in the tree. When and where one is made is the server's business.
- `controller` moves every character in the tree. It is the simulation of a player's own character, which runs on that player's client; see [character ownership](../project-overview.md#character-ownership). `Characters::move_only(mine)` leaves some characters to another simulation: `mine` is asked each step about each character and says whether this controller moves it. One it does not move gets no body and nothing of it is written, but its parts are still kept from physics, so they stay where the other side's word puts them. `Characters::take_entered()` gives the states each character it moves entered since the last call, in order, for a client to [tell its server](characters-over-the-wire.md#the-character-across-the-wire).
- `follow` fires, on a copy of a character the other side moves, the signals the controller would: `Follower` on a game server.

## What a character is

A character is a `Humanoid` whose parent, other than `Workspace` itself, holds a part named `HumanoidRootPart`. The controller needs nothing else, so a rig's parts and joints go in the same model without changing it. The root part is found by name, as `Humanoid.RootPart` is in Studio; `Model.PrimaryPart` is not consulted. A second `Humanoid` beside the first moves nothing.

`build_character(&mut DataModel, &CharacterSettings, CFrame)` makes the smallest one under `Workspace`: a `Model` holding a `Part` named `HumanoidRootPart` at the given `CFrame`, 2 by 2 by 1 studs and fully transparent, and a `Humanoid` with `RigType` R15. The root part is the model's `PrimaryPart`. The model is parented last.

`CharacterSettings` holds the model's name, `WalkSpeed`, `JumpHeight`, `JumpPower`, `UseJumpPower`, `MaxSlopeAngle` and `HipHeight`. Its defaults are those of the `StarterPlayer` class and a hip height of 2. `CharacterSettings::from_starter_player(&DataModel)` reads the first five from the place's `StarterPlayer`. The hip height belongs to the rig.

## What scripts and the controller share

The script crate and the controller do not know each other. Both read and write the `Humanoid` in the tree, through `placewright_core::humanoid`:

| Property | Written by | Read by |
|---|---|---|
| `WalkDirection`, hidden from scripts | `Humanoid:Move` | The controller |
| `NetworkHumanoidState`, hidden from scripts | The controller, and `Humanoid:ChangeState` | `Humanoid:GetState`, and the controller: a state it did not write is a request |
| `Jump` | A script sets it true; the controller sets it false | Both |
| `MoveDirection`, `FloorMaterial` | The controller | Scripts, which cannot set them |
| `AssemblyLinearVelocity` of the root part | The controller, quietly, every step | Scripts, which cannot yet set it |
| `WalkSpeed`, `JumpHeight`, `JumpPower`, `UseJumpPower`, `HipHeight`, `MaxSlopeAngle`, `AutoRotate` | Scripts | The controller, every step |

The two hidden properties are in the class data as hidden and not scriptable. `HumanoidState` is the `HumanoidStateType` enum in the core.

Which states a `Humanoid` may enter is no property: `humanoid::set_state_enabled` and `humanoid::state_enabled` keep it [with the instance](instance-tree.md), every state enabled until something says otherwise. `Humanoid:SetStateEnabled` and `GetStateEnabled` are to write and read it; the controller reads it for `Swimming`.

## The script API of a Humanoid

- **Properties** are those of the class data. `Health`, `MaxHealth` and `BreakJointsOnDeath` are the server's; see [health and death](players.md#health-and-death). `Sit` and `PlatformStand` are held and do nothing.
- **`Move(direction, relativeToCamera)`** keeps the direction to walk in. With `relativeToCamera` the direction is turned, when the call is made, by the turn of `Workspace.CurrentCamera` about the vertical, so that -Z is the way the camera faces along the ground. The errors are Studio's: `Argument 1 missing or nil`, `Unable to cast double to Vector3`, `Unable to cast string to bool`.
- **`GetState()`** gives the state: `None` for a `Humanoid` nothing has simulated, as in Studio.
- **`ChangeState(state)`** takes an item, an item's name or an item's number. Nil, `None` and a name that is no state do nothing. An item of another enum raises `Unable to cast Material to HumanoidStateType`, as in Studio.
- **Signals:** `StateChanged(old, new)`, `Running(speed)`, `Swimming(speed)`, `Jumping(active)` and `FreeFalling(active)` are fired by the controller, and `Died` and `HealthChanged(health)` by the [server](players.md#health-and-death). `MoveToFinished`, `Seated`, `Climbing`, `GettingUp`, `FallingDown`, `PlatformStanding`, `Ragdoll` and `Strafing` can be connected and never fire.

## One step

The host calls `Characters::step(&mut DataModel, &mut Physics, dt)` where it would call `Physics::step`, inside the function it gives `Runtime::set_simulation`. In order:

1. `drive`: finds the characters, claims their parts, gives each a body, and turns what its `Humanoid` was asked into the body's velocity. Changes of state and their signals are queued here.
2. `Physics::step`: the world moves.
3. `settle`: each root part's `CFrame` is written from its body, upright and turned the way the character faces, with `set_quietly`.

Driving comes first so that a `Move` or a jump asked for in this step's `Stepped` moves the character in this step. Settling comes last so that the root part and every other part are where the same moment of the world has them. The signals queued in `drive` reach scripts at the step's last resumption point, or right after the simulation in immediate mode.

A root part whose `CFrame` is not the one last written was moved by a script: the body is moved there, keeps its velocity, and takes the turn about the vertical from it. An anchored root part holds the character still.

## The body

One upright capsule that cannot rotate and has no friction and no bounce, under the root part's `BodyId`. No part of a character is a box: the capsule is all of it that collides.

| Measure | Is | With the default root part |
|---|---|---|
| Radius | Half the root part's width | 1 |
| Height | The root part's height and 1 stud of room for a head | 3 |
| Underside | Level with the root part's underside | |
| Standing height | The underside is held `HipHeight` above the floor, so the root part's centre is `HipHeight` and half its height above it | 3 above the floor at `HipHeight` 2 |

The capsule does not stand on the floor: nothing of the character touches it. That is the root part of a character as Roblox documents it, and it makes the legs no part of what collides, so a step lower than the hip height is walked up and down. For a `Humanoid` whose `RigType` is R6 the height of the part named `Left Leg` is added to the hip height, as documented.

The floor is found each step with `ground`: the capsule swept down. While a floor holds the character its gravity is off and the controller sets its vertical velocity; in the air gravity is on and the controller leaves the vertical velocity alone.

- A floor steeper than `MaxSlopeAngle` is no floor. The character falls onto it and slides down, in `Freefall`.
- A floor whose normal is more than about 18 degrees from straight up must also lie under the middle of the capsule, found with a ray, to hold it. That tells a slope from the edge of a ledge, which the capsule touches the same way.
- A character on the floor stays on it while it is no more than 0.5 studs above its standing height. One in the air lands when it would pass its standing height within the step, and not while it rises faster than 1 stud a second.

## Movement

Every number here is a choice for the feel pass to tune, not a measurement.

| What | How |
|---|---|
| Walking | The horizontal velocity moves towards `MoveDirection` times `WalkSpeed` by at most 120 studs per second each second on the floor: 0 to 16 in 0.13 seconds |
| In the air | The same, at 60 |
| `MoveDirection` | The direction asked for, flattened to the ground and no longer than 1. A shorter one walks slower |
| On a slope | The vertical velocity follows the floor, so the horizontal speed stays the walk speed |
| Height | An error in the standing height is taken out at 20 times its size a second; on the step it lands, at once, which ends the fall at the standing height |
| Turning | With `AutoRotate`, towards the direction walked at 720 degrees a second, in the air too. Otherwise the turn is kept |
| Jumping | The vertical velocity becomes `JumpPower` if `UseJumpPower`, else the square root of 2 times `Workspace.Gravity` times `JumpHeight`. With 7.2 and 196.2 the rise is about 7.17 studs: steps of 1/240 of a second cost 0.03 |

## Swimming

A character swims in the [terrain's water](physics.md#water), read each step from `Physics::terrain_water()` at the centre of its root part. Every number is a choice, not a measurement.

| What | How |
|---|---|
| Starting | The root part's centre is at least `FLOAT_DEPTH` (1 stud) under the surface, the character is not jumping or rising, and `Swimming` is enabled |
| Stopping | The root part's centre comes out of the water. A character whose `Swimming` is disabled is never in it: it sinks under gravity and walks on the bottom |
| Floating | With no gravity, its vertical velocity moves towards `FLOAT_GAIN` (4) times how far it is from `FLOAT_DEPTH` under the surface, never faster than it swims |
| Swimming | The velocity moves towards the walk direction, up and down included and no longer than 1, times `SWIM_SPEED` (1) times `WalkSpeed`, by at most `SWIM_ACCELERATION` (60 studs per second squared). Floating counts less the more the swim is up or down. `MoveDirection` is that direction and `FloorMaterial` is `Water` |
| `Jump` | Within `JUMP_OUT_DEPTH` (half a stud) of its floating depth, it jumps out as from the floor. Deeper, it swims up at its full speed |
| Near the shore | Where the ground under it is above its standing height, it is lifted to it as a standing character is, so it climbs a bank and leaves the water running |
| Turning | As walking |

## States

A new character is in `None` until its first step.

| From | To | When |
|---|---|---|
| `Running`, `Landed` | `Jumping` | `Jump` is true and a floor holds it. `Jump` is set false in the same step, jump or no jump, so one asked for in the air is dropped |
| Any | `Jumping` | A script called `ChangeState(Jumping)`: it jumps from where it is, the air included |
| Any but `Jumping` | `Swimming` | It is deep enough in water, as [swimming](#swimming) says. This is looked at before the floor |
| `Swimming` | `Jumping` | `Jump` is true near the surface |
| `Jumping` | `Freefall` | The next step |
| `Freefall` | `Landed` | A floor holds it |
| `Landed` | `Running` | The next step, if a floor still holds it |
| Any but `Jumping` and `Freefall` | `Freefall` | No floor holds it |
| Any other | `Running` | A floor holds it |
| Any | `Dead` | The state was set to `Dead`, by the [server](players.md#health-and-death) or by `ChangeState`. Nothing leaves it: the controller lets the character go |

`ChangeState` to any other state sets it at once. The next step fires `StateChanged` for it and then moves on from it by the table. A jump with no speed, from a `JumpHeight` or `JumpPower` of zero, does not happen.

A change fires, in order: `Jumping(false)` or `FreeFalling(false)` for the state left, `StateChanged(old, new)`, then `Jumping(true)` or `FreeFalling(true)` for the state entered. `Running(speed)` fires on entering `Running`, and while in it whenever the speed over the ground differs from the last one told by more than 0.1 studs a second or stops being zero or becomes zero. `Swimming(speed)` fires the same way for `Swimming`, with the speed in every direction. A `Follower` fires both from what the owner reports. `MoveDirection`, `FloorMaterial` and `Jump` fire their change signals when the controller changes them. `FloorMaterial` is the `Material` of the part that holds the character, and Air when none does. On the [terrain](physics.md#terrain) it is the material of the voxel nearest the ground under the middle of the capsule.
