# The character

Part of the [headless core design](../core-design.md): what a character is and how the controller moves it.

`placewright-character` has two modules, kept apart because they end up on different sides of the wire:

- `build` makes a character in the tree. When and where one is made is the server's business.
- `controller` moves every character in the tree. It has a file for each thing it does: walking, swimming, climbing, sitting, lying loose, walking to a point, pushing, weighing, and what of its body collides. It is the simulation of a player's own character, which runs on that player's client; see [character ownership](../project-overview.md#character-ownership). `Characters::move_only(mine)` leaves some characters to another simulation: `mine` is asked each step about each character and says whether this controller moves it. One it does not move gets no body and nothing of it is written, but its parts are still kept from physics, so they stay where the other side's word puts them. `Characters::take_entered()` gives the states each character it moves entered since the last call, in order, for a client to [tell its server](characters-over-the-wire.md#the-character-across-the-wire).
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
| `AssemblyLinearVelocity` of the root part | The controller, quietly, every step | Scripts. One they set is taken as the body's velocity |
| `WalkToPoint`, `WalkToPart` | `Humanoid:MoveTo` and scripts | The controller; see [walking to a point](#walking-to-a-point) |
| `Sit`, `PlatformStand`, `EvaluateStateMachine` | Scripts, and the [server](seats-tools-teams.md#seats) for `Sit` | The controller |
| `WalkSpeed`, `JumpHeight`, `JumpPower`, `UseJumpPower`, `HipHeight`, `MaxSlopeAngle`, `AutoRotate` | Scripts | The controller, every step |

The hidden properties are in the class data as hidden and not scriptable. `HumanoidState` is the `HumanoidStateType` enum in the core.

Which states a `Humanoid` may enter is no property: `humanoid::set_state_enabled` and `humanoid::state_enabled` keep it [with the instance](instance-tree.md), every state enabled until something says otherwise. `Humanoid:SetStateEnabled` and `GetStateEnabled` write and read it, and the controller enters no state that is off.

## The script API of a Humanoid

- **Properties** are those of the class data. `Health`, `MaxHealth` and `BreakJointsOnDeath` are the server's; see [health and death](players.md#health-and-death). The rest of its members are in [the feature list](../features/characters.md).
- **`Move(direction, relativeToCamera)`** keeps the direction to walk in. With `relativeToCamera` the direction is turned, when the call is made, by the turn of `Workspace.CurrentCamera` about the vertical, so that -Z is the way the camera faces along the ground. While the state is `Swimming` it is turned by the whole of the camera's turn, so that looking down and moving forward dives. The errors are Studio's: `Argument 1 missing or nil`, `Unable to cast double to Vector3`, `Unable to cast string to bool`.
- **`GetState()`** gives the state: `None` for a `Humanoid` nothing has simulated, as in Studio.
- **`ChangeState(state)`** takes an item, an item's name or an item's number. Nil, `None` and a name that is no state do nothing. An item of another enum raises `Unable to cast Material to HumanoidStateType`, as in Studio.
- **Signals:** `StateChanged(old, new)`, the signal of each state, and `MoveToFinished(reached)` are fired by the controller, and `Died` and `HealthChanged(health)` by the [server](players.md#health-and-death). `Seated(active, seat)` gives the seat.

## One step

The host calls `Characters::step(&mut DataModel, &mut Physics, dt)` where it would call `Physics::step`, inside the function it gives `Runtime::set_simulation`. In order:

1. `drive`: finds the characters, claims their parts, gives each a body, and turns what its `Humanoid` was asked into the body's velocity. Changes of state and their signals are queued here.
2. `Physics::step`: the world moves.
3. `settle`: each root part's `CFrame` is written from its body, turned the way the character faces and upright, or leaning as it [swims](#swimming), with `set_quietly`.

Driving comes first so that a `Move` or a jump asked for in this step's `Stepped` moves the character in this step. Settling comes last so that the root part and every other part are where the same moment of the world has them. The signals queued in `drive` reach scripts at the step's last resumption point, or right after the simulation in immediate mode.

A root part whose `CFrame` is not the one last written was moved by a script: the body is moved there, keeps its velocity, and takes the turn about the vertical from it, and the lean too while it swims. An anchored root part holds the character still.

## The body

One upright capsule that cannot rotate and has no friction and no bounce, under the root part's `BodyId`. It stands for the head, the torso and the root part, and collides while any of them has `CanCollide` on. Every other part that has it on, such as an arm, a tool or a hat, is a solid the capsule carries, in the place its joint puts it.

After each step a `Humanoid` sets `CanCollide` on for the head and the torso and off for the arms and legs, as Roblox documents, so a script that wants an arm to collide says so in every step, or turns `EvaluateStateMachine` off.

The body weighs what the character's parts weigh together, all it holds and wears included.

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
| On a floor that moves | It is carried along and turned with it, and `Running` tells its speed over that floor |
| `AutoJumpEnabled` | Walking into something it can jump onto, it jumps, for a player with a touch screen and no keyboard |
| `MoveDirection` | The direction asked for, flattened to the ground and no longer than 1. A shorter one walks slower |
| On a slope | The vertical velocity follows the floor, so the horizontal speed stays the walk speed |
| Height | An error in the standing height is taken out at 20 times its size a second; on the step it lands, at once, which ends the fall at the standing height |
| Turning | With `AutoRotate`, towards the direction walked at 720 degrees a second, in the air too. Otherwise the turn is kept |
| Jumping | The vertical velocity becomes `JumpPower` if `UseJumpPower`, else the square root of 2 times `Workspace.Gravity` times `JumpHeight`. With 7.2 and 196.2 the rise is about 7.17 studs: steps of 1/240 of a second cost 0.03 |

## Weight and pushing

- **Weight.** A character presses on the loose part it stands on, at its feet, with its weight: a plank half over a ledge tips. What falls away under it is pressed less and what lifts it more, up to `MOST_WEIGHTS` (4) of its weight. One that lands gives the part the blow that brings the two to one speed.
- **Riding.** One in a [seat](seats-tools-teams.md#seats) adds its mass and its colliding parts to the seat's body, where it sits.
- **Pushing.** Each loose body within reach, along the way it walks or, when it walks nowhere, the way it is thrown or carried, is brought towards a little more than its speed by at most `PUSH_FORCE` (20,000): up to 8 bodies in a step, the nearest first. It does not push what it stands on.
- All of it is done by the side that moves the part, whichever side moves the character. A part another side moves feels it after the time the word takes to cross.

**Proposed:** the press worked out from how the floor moves, as the capsule floats over it and touches nothing; its limit; and the force of a push.

## Swimming

A character swims in the [terrain's water](physics.md#water), read each step from `Physics::terrain_water()`. Its numbers are set to [what Studio does](../terrain-place.md#swimming); depths are of the root part's centre under the surface.

| What | How |
|---|---|
| Starting | The root part's underside reaches the water, the character is not jumping, and `Swimming` is enabled. One in the air is taken in `FALL_INTO_WATER` (0.35 studs) sooner. The water is looked for where the character was a step ago, which lets a held `Jump` leap again from the surface |
| Stopping | The underside is more than `LEAVE_WATER` (0.2 studs) over the water. The state goes through `GettingUp` for a step |
| Treading water | Asked for no direction, it comes to `FLOAT_DEPTH` (0.75), rising at `RISE_SPEED` (4.9 studs a second) at most, whatever its `WalkSpeed` |
| Swimming level | A direction less steep than `DIVE_SLOPE` (0.46 of its length, about 27 degrees) is swum level, at `SWIM_SPEED` (0.72) times `WalkSpeed`, rising at `SWIM_LIFT` (1.46) until the centre is at the surface, where it is `SURFACE_SWIM_SPEED` (0.775) times |
| Swimming up and down | A steeper one is followed at `SWIM_SPEED` times `WalkSpeed` with `SWIM_LIFT` added upwards, and never faster up than `SWIM_UP_LIMIT` (10.4). Swimming up does not leave the water: it stops `BREACH` (0.4) above the surface |
| Changing speed | It closes on the velocity it swims at by `SWIM_RESPONSE` (40 a second), and on the one it drifts at by `WATER_DRAG` (14), which also slows one that falls in |
| `Jump` | Less than `JUMP_OUT_DEPTH` (4) deep, it leaps out as from the floor. Deeper, it swims up at `JUMP_SWIM_SPEED` (13.4), or `JUMP_SWIM_LIFT` (1.7) faster upwards while swimming along |
| The body | It turns towards the way it swims, whatever `AutoRotate` says, and tips forward: lying flat when swimming level, by `TILT_SHARE` (0.75) of the slope when swimming up or down, upright when treading water. The root part's `CFrame` leans; the capsule stays upright |
| Near the shore | Where the ground under it is above its standing height, less `PRONE_DROP` (0.8) when lying flat, it is lifted to it, so it climbs a bank and leaves the water running. What a steep bank gives it upwards is no leap |
| `Swimming` disabled | It sinks in `Freefall` at `SINK_SPEED` (12.5) and walks on the bottom |

`MoveDirection` is the direction asked for, up and down included, and `FloorMaterial` is `Air`.

## Climbing

A character that walks towards a `TrussPart` or a ladder within `CLIMB_REACH` (0.75 studs) of its capsule takes hold of it. A ladder is parts one over another with `RUNG_GAP` (0.25 to 2.5 studs) of space between them, none more than half a stud ahead of the next, found by rays a quarter of a stud apart. So a wall is no ladder, nor is a stair. **Proposed:** those numbers; Roblox documents only that trusses and such ladders are climbed.

- Walking towards it climbs at `CLIMB_SPEED` (0.7) times `WalkSpeed`, as documented, and walking away climbs down. Asked for nothing, it holds on.
- A jump lets go. Over the top it steps onto what is there, and at the bottom it walks off. It takes no hold again for half a second.
- `Climbing(speed)` tells how fast, down as a negative speed.

## Sitting

In a [seat](seats-tools-teams.md#seats), the character is `Seated` and placed from the seat's weld each step: its own body is held and hits nothing, and [its colliding parts](seats-tools-teams.md#seats) are solid as parts of the seat's. With `Sit` set and no seat it sits where it is, half a stud up, and does not walk. A jump clears `Sit` and it leaps off.

## Lying loose

In `FallingDown`, `Ragdoll`, `PlatformStanding`, `Physics` and `Flying` the character is left to physics as one box that turns. One that stood is tipped over as it lets go. It gets up from `FallingDown` after 3 seconds and from `Ragdoll` after 1, through `GettingUp` for 0.4; from `PlatformStanding` when `PlatformStand` is set false; from the others when a script says so. **Proposed:** those times, the one box in place of loose limbs, and that nothing but a script or `PlatformStand` makes a character fall over: Roblox does not document when one trips.

With `EvaluateStateMachine` off the state changes only when a script changes it, and a [`ControllerManager`](controllers.md) may hold the character up and move it.

## Walking to a point

`MoveTo(point, part)` sets `WalkToPoint` and `WalkToPart`; with a part, the point is in the part's own space and moves with it. The character walks straight there. `MoveToFinished(true)` fires within `ARRIVAL` (1 stud) of it over the ground, and `MoveToFinished(false)` after `WALK_SECONDS` (8, as documented). A `Move` in another direction ends the walk; the signal still comes. **Proposed:** how near counts as there.

## States

A new character is in `None` until its first step.

| From | To | When |
|---|---|---|
| Any | One of those [left to physics](#lying-loose) | A script asked, or `PlatformStand` is set |
| Any | `Seated` | `Sit` is true, or a seat holds it |
| `Seated` | `Jumping` | `Jump` is true |
| `Running`, `Freefall`, `Climbing` | `Climbing` | It walks into something [to climb](#climbing) |
| `Running`, `Landed` | `Jumping` | `Jump` is true and a floor holds it. `Jump` is set false in the same step, jump or no jump, so one asked for in the air is dropped |
| Any | `Jumping` | A script called `ChangeState(Jumping)`: it jumps from where it is, the air included |
| Any but `Jumping` | `Swimming` | It has reached the water, as [swimming](#swimming) says. This is looked at before the floor |
| `Swimming` | `Jumping` | `Jump` is true near the surface |
| `Swimming` | `GettingUp` | It is out of the water. The next step moves on by the rows below |
| `Jumping` | `Freefall` | The next step |
| `Freefall` | `Landed` | A floor holds it |
| `Landed` | `Running` | The next step, if a floor still holds it |
| Any but `Jumping` and `Freefall` | `Freefall` | No floor holds it |
| Any other | `Running` | A floor holds it |
| Any | `Dead` | The state was set to `Dead`, by the [server](players.md#health-and-death) or by `ChangeState`. Nothing leaves it: the controller lets the character go, whose parts are then loose ones, but for the root part of one [whose joints broke](players.md#health-and-death) |

`ChangeState` to any other state sets it at once. The next step fires `StateChanged` for it and then moves on from it by the table. A jump with no speed, from a `JumpHeight` or `JumpPower` of zero, does not happen.

A change fires, in order: `Jumping(false)` or `FreeFalling(false)` for the state left, `StateChanged(old, new)`, then `Jumping(true)` or `FreeFalling(true)` for the state entered. `Running(speed)` fires on entering `Running`, and while in it whenever the speed over the ground differs from the last one told by more than 0.1 studs a second or stops being zero or becomes zero. `Swimming(speed)` fires on entering `Swimming`, and while in it whenever the speed in every direction differs from the one last told by more than a twentieth of it or becomes or stops being zero; under half a stud a second is told as zero. A `Follower` fires both from what the owner reports. `MoveDirection`, `FloorMaterial` and `Jump` fire their change signals when the controller changes them. `FloorMaterial` is the `Material` of the part that holds the character, and Air when none does. On the [terrain](physics.md#terrain) it is the material of the voxel nearest the ground under the middle of the capsule.
