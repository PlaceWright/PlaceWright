# Players, spawning and respawning

Part of the [headless core design](../core-design.md): joining, loading a character, spawning, health, death and respawning.

`placewright-players` is the server's side of a player: it makes and destroys instances and decides where a character stands. It knows nothing of input, the camera, drawing or how a character moves, which are the client's; see [character ownership](../project-overview.md#character-ownership). Its time is the seconds it is stepped with, and its random numbers come from the host.

The script runtime holds one `Server` and steps it. A game server calls `Runtime::add_player(&User)` for each client that joins, with the user the client named. The headless command has one tree and no client, so it calls `Runtime::add_local_player(&User)` instead, after `start_scripts`, with `User::default()`: the name and display name `Player` and the `UserId` 1. A client's runtime is told `Runtime::follow_server()` at startup: its tree is a copy, so it adds no player and loads no character, and [only watches health](#health-and-death). `Runtime::set_spawn_random` gives the server the host's random numbers; without them its choices follow a fixed sequence, so a run is repeatable.

## Joining

`add_player` and `add_local_player` do, in order:

1. Make a `Player` under `Players` with `Name`, `DisplayName`, `UserId` and `Neutral` true, holding an empty `PlayerGui`, `PlayerScripts`, `Backpack` and `StarterGear`. Its `CharacterAppearanceId` is its `UserId`.
2. `add_local_player` alone sets `Players.LocalPlayer`; a game server has none. `PlayerAdded(player)` fires.
3. A resumption point, so a listener of `PlayerAdded` can connect to `CharacterAdded` in time.
4. If `Players.CharacterAutoLoads` is true, loads the character as below. By then the player is on a [team](seats-tools-teams.md#teams).
5. A resumption point.

`Runtime::remove_player` fires `PlayerRemoving` with the player and the reason, lets its listeners run, and then destroys the character and the `Player`; a game server calls it on [every way out](remotes.md#disconnecting-a-player).

The scripts of `StarterPlayerScripts` and `StarterCharacterScripts` reach the player through [the starter containers](client-scripts.md#the-starter-containers), which listen to the player. `StarterGui` is [copied by the client](gui.md#startergui).

## Loading a character

`Server::load_character`, which is `Player:LoadCharacter()`, the first spawn and every respawn:

1. `CharacterRemoving(old)` fires and the old character is destroyed, if there is one.
2. The `Backpack` is emptied and [filled again](seats-tools-teams.md#tools) from `StarterPack` and `StarterGear`, and the `PlayerGui` is emptied, except of a GUI whose `ResetOnSpawn` is off. That is the server's tree; the client [renews its own interface](gui.md#startergui).
3. A spawn point is chosen.
4. The character is built: a copy of the `Model` named `StarterCharacter` under `StarterPlayer` if there is one, else the default rig. The rig's `Humanoid` is a copy of the `Humanoid` named `StarterHumanoid` under `StarterPlayer` if there is one, keeping the rig's `HipHeight`, `RigType` and `Animator`; otherwise it takes `WalkSpeed`, `JumpHeight`, `JumpPower`, `UseJumpPower`, `MaxSlopeAngle`, `BreakJointsOnDeath`, `AutoJumpEnabled` and the two display distances from `StarterPlayer`.
5. The model is named after the player, its `Humanoid.DisplayName` is the player's, and its `Health` is its `MaxHealth`.
6. The root part is put upright over the spawn point, `HipHeight` and half its own height above it, and for an R6 body the length of a leg as well, which is where it stands, and turned the way the spawn faces along the ground. The rest of the model goes with it, and the jointed parts are placed from it.
7. If the spawn's `Duration` is above zero, the character gets a `ForceField`, destroyed that many seconds later. The scene [draws it](rendering.md#the-scene). The Baseplate's spawn has a `Duration` of 0, so a character there gets none; a `SpawnLocation` new from Studio has 10.
8. It is dressed, if there is [a look](appearance.md#a-players-own-look) for it, once the models that names have come. A player's first character also waits for what its client says was chosen, 3 seconds at most.
9. The character is parented to `Workspace` and `Player.Character` is set. `CharacterAdded(character)`, the change of `Character` and `CharacterAppearanceLoaded(character)` are told in that order.

A script that calls it yields, as documented, and goes on in the next step, after the listeners of those signals. The character is there as soon as it is called, and an error is raised at once. **Proposed:** the one step.

## The spawn point

- `Player.RespawnLocation` is used if it is a `SpawnLocation` under `Workspace` that is open to the player.
- Otherwise the candidates are every `SpawnLocation` under `Workspace` whose `Enabled` is true and that is open to the player, and the host's random number picks one.
- A spawn is open to a player if its `Neutral` is true, or if the player's `Neutral` is false and the two `TeamColor`s are equal.
- The point is the middle of the spawn's top: its position raised by half its extent along the vertical, however it is turned.
- With no candidate the point is the origin, facing -Z.
- If the root part of a character already stands within `SPAWN_CLEARANCE` (3 studs) of the point, across the ground, the point moves to the first that is clear on rings round it, 3 studs apart, starting at the pad's right and going round, as long as it stays on the pad. With none clear it stays in the middle. **Proposed:** Roblox does not document where a second character goes on a spawn that is taken; ours must not be put inside another, which the physics would push apart.

On the Baseplate the root part's centre is at (0, 4, 0): the pad's top is at 1, the hip height is 2 and the root part is 2 tall.

## Health and death

The server's `health` module looks at every `Humanoid` under `Workspace` once a step. It compares; it does not listen to signals.

- `Health` is held between 0 and `MaxHealth`. A change since the last step fires `HealthChanged(health)`.
- A `Humanoid` dies when its `Health` is 0, when a script put it in the `Dead` state, or when its character had a root part and has none.
- Dying sets `Health` to 0 and the state to `Dead`, stops the walk and fires `Died`. From then on `Health` is put back to 0 and the state to `Dead` every step.
- With `BreakJointsOnDeath` true, every joint under the character is destroyed and every part but the root is tipped 20 degrees, each another way, so that the rig is seen to come apart. The parts are then the world's own. They collide with nothing, the head and torso among them from then on, so they drop through the floor and are destroyed as they pass `Workspace.FallenPartsDestroyHeight`, a little over two seconds later on the Baseplate. This is what Studio shows of a dead R15 character: its limbs drop through the floor and only its root part lies there. The tip is ours.
- With it false, a player's R15 character goes limp (`limp.rs`), as in Studio, where a new place's characters die so: the Baseplate has `ClassicDeath` on and `CharacterBreakJointsOnDeath` off, and the second is what counts. Every `Motor6D` stays but is switched off, so no animation moves its part, and a `BallSocketConstraint` holds the part instead, or a `RigidConstraint` the lower torso to the root part. The limbs collide from then on, but not with parts at most two joints away, by a `NoCollisionConstraint` for each such pair. **Proposed:** how far each joint turns, and its friction. A knee and an elbow bend one way only.
- Any other character whose joints stay, one from `StarterCharacter`, an R6 one or one that is no player's, falls over as the one body it is, its head and torso colliding, so a game can play its own animation of the death. **Proposed:** it is tipped backwards at 5 radians a second as it dies, since a body that drops straight down on its torso would balance there.
- A character whose root part is unanchored and below `Workspace.FallenPartsDestroyHeight` has every part destroyed, all in the same step, which kills its `Humanoid`. The physics step never sees a character's parts, so the two do not meet.
- With `RequiresNeck` on, a `Humanoid` whose character had a joint named `Neck` and lost it dies. One whose `Dead` state is disabled does not die.
- A player's character that lives and is hurt gains a hundredth of its `MaxHealth` each second, unless it holds a script named `Health`, which then does the healing. This is what Roblox's own default script does.
- `Humanoid:TakeDamage(amount)` takes the amount from `Health`, within the same range, unless a `ForceField` is in the character, its root part or a model around it, or the `Humanoid` is dead. A negative amount heals.

A runtime that [follows a server](client-and-server.md#which-side-does-what) does all of this to its own copy but the fall and the breaking of joints: a character below the height keeps its parts there until the server, which is told where it is, takes them away, and a dead character's joints go, and its parts lie, where the server's changes say. So `HealthChanged` and `Died` fire on a client too, and its copy of a character that died comes apart as the server's does.

The [controller](character.md) lets go of a character whose state is `Dead`: `StateChanged` fires for it, `MoveDirection` is zero, its capsule leaves the world and only its root part is kept from physics, where it died.

## Respawning

When the `Humanoid` of a player's character has died and `Players.CharacterAutoLoads` is true, the player is given `Players.RespawnTime` seconds, read at that moment. The step in which that time is up loads a new character. At 60 steps a second and the Baseplate's 3 seconds that is 180 steps after the step of the death. With `CharacterAutoLoads` false nothing respawns; a script calls `LoadCharacter`. A character a script destroys is not replaced.

## The script API of players

- **`Players`:** `LocalPlayer`, `RespawnTime` and `CharacterAutoLoads` are properties from the class data. `GetPlayers()` lists the `Player` children in the order they joined. `GetPlayerFromCharacter(model)` gives the player whose `Character` is that instance, or nil. Signals: `PlayerAdded(player)`, `PlayerRemoving(player, reason)`.
- **`Player`:** `Name`, `DisplayName`, `UserId`, `Character`, `RespawnLocation`, `Neutral` and `TeamColor` are properties. `LoadCharacter()` and `LoadCharacterAsync()` are the same call. On a client they raise `LoadCharacter failed: a character can only be loaded by the game server`. Signals: `CharacterAdded(character)`, `CharacterRemoving(character)`, `CharacterAppearanceLoaded(character)`.
- The other methods and what each answers are in [the feature list](../features/players.md). Those that ask the platform about people are in `characters/social` of the script crate.
- In deferred mode a listener of `CharacterRemoving` runs once the new character is in place, and one of `CharacterAdded` at the next resumption point, when the character is already in `Workspace`.

## One step of the server

The runtime runs `Server::step` inside [a scheduler step](scheduler-and-luau.md#the-task-scheduler), after the host's simulation and the placing of jointed parts and before `PostSimulation`:

1. A `ForceField` whose time is up is destroyed.
2. Health and death, as above.
3. A player whose character died starts its respawn time.
4. A player whose respawn time is up gets a new character.
5. Accessories, colours and sizes that scripts changed, as [appearance](appearance.md) says.
6. [Teams, tools and seats](seats-tools-teams.md).
