# Client scripts and the defaults

Part of the [headless core design](../core-design.md): where client scripts run, the starter containers and the default control, camera, animation and sounds scripts.

A client script is a `LocalScript`, or a `Script` whose `RunContext` is Client. It runs only in a runtime that has a local player, and only the host gives it one, at startup, with `Runtime::start_client_scripts(player)`. Nothing else asks which side a runtime is on: one that is never given a local player never starts a client script. The player gives its runtime one; the headless command does not.

## Where client scripts run

An enabled client script runs when it is under the local player's `PlayerScripts`, `PlayerGui` or `Backpack`, under `Player.Character`, or under `ReplicatedFirst`, however deep.

- `start_client_scripts` starts the ones already there: those in `ReplicatedFirst`; then, once `game.Loaded` has [fired](remotes.md#loading), the player's and the character's. A resumption point follows each.
- From then on one starts when it arrives. The runtime listens to `DescendantAdded` on the root, and to the player's `CharacterAdded` and the change of its `Character`, which finds the scripts of a character that was in the tree before the player named it. So a script starts at the resumption point that delivers its arrival, or at once in immediate mode.
- Each runs in its own thread, with `script` set and its full name as chunk name, and [stops](scheduler-and-luau.md#starting-and-stopping) as a server script does.
- A `Script` whose `RunContext` is Client also runs in `Workspace`, `ReplicatedStorage`, `StarterPlayerScripts` and `StarterCharacterScripts`.
- Server scripts start as before, with `start_scripts`. A `LocalScript` anywhere else, such as `Workspace` or `StarterPlayerScripts` itself, does not run.

## The starter containers

`placewright_starter::starter::attach(&Rc<RefCell<DataModel>>, player)` gives a player what the starter containers hold, now and for as long as it lasts:

1. The player takes these properties of `StarterPlayer`: `CameraMaxZoomDistance`, `CameraMinZoomDistance`, `CameraMode`, `DevCameraOcclusionMode`, `DevComputerMovementMode`, `DevComputerCameraMovementMode` as `DevComputerCameraMode`, `DevTouchMovementMode`, `DevTouchCameraMovementMode` as `DevTouchCameraMode`, `EnableMouseLockOption` as `DevEnableMouseLock`, `AutoJumpEnabled`, `NameDisplayDistance`, `HealthDisplayDistance`, and `LoadCharacterAppearance` as `CanLoadCharacterAppearance`.
2. Each child of `StarterPlayerScripts` is copied into the player's `PlayerScripts`.
3. Each child of `StarterCharacterScripts` is copied into the player's character, if it has one, and into every later one: `attach` listens to the player's `CharacterAdded` and to the change of its `Character`.

A copy is the whole subtree, and a reference inside it to an instance inside it points at the copy. A child is left out if the target already holds one of its name and class, so copying twice adds nothing. `copy_player_settings`, `copy_player_scripts` and `copy_character_scripts` do each part alone, as plain functions of the tree.

Whoever decides the tree calls `attach`: a game server, for each player that joins. A client holds a copy of the server's tree, and what `attach` made there arrives with the rest. It calls `attach_defaults(model, player)` instead, which does steps 2 and 3 for the [default scripts](#the-default-scripts) alone, the one thing a server does not send.

**Proposed:** the server fills each player's `PlayerScripts` and tells it to that player alone, so that one rule covers every starter container. Roblox's reference pages label `PlayerScripts` "Not Replicated", which suggests that there the client fills it.

`StarterGui` is copied by the client itself, with each new character: see [the interface](gui.md#startergui).

## The default scripts

Six `LocalScript`s, original Luau written against the script API of the [design](../core-design.md#topic-files), in `assets/scripts/` and compiled into the starter crate, which a game server and a client both link. `placewright_starter::defaults::install(&mut DataModel, Wanted)` puts them into the place before any player's scripts are copied, and makes `StarterPlayer` and its two containers if the place lacks them:

| Script | File | Goes into | Left out when |
|---|---|---|---|
| `DefaultControl` | `control.luau` | `StarterPlayerScripts` | It holds a child named `PlayerModule` or `DefaultControl`, or `StarterPlayer.CreateDefaultPlayerModule` is false |
| `DefaultCamera` | `camera.luau` | `StarterPlayerScripts` | The same, with `DefaultCamera` |
| `DefaultTools` | `tools.luau` | `StarterPlayerScripts` | It holds a child named `DefaultTools` |
| `DefaultNames` | `names.luau` | `StarterPlayerScripts` | It holds a child named `DefaultNames` |
| `DefaultAnimate` | `animate.luau` | `StarterCharacterScripts` | It holds a child named `Animate` or `DefaultAnimate` |
| `DefaultSounds` | `sounds.luau` | `StarterPlayerScripts` | It holds a child named `RbxCharacterSounds` or `DefaultSounds` |

So a place's own `PlayerModule`, `Animate` or `RbxCharacterSounds` replaces the default, as on Roblox; a place that names a script as ours replaces that one alone. `Wanted` lets the host leave any of them out. The sounds script plays the [death sound](sound.md#the-death-sound).

**Both sides carry a copy, and none crosses.** A game server installs all of them when it starts, so its tree shows them where Studio does, and [`attach`](#the-starter-containers) copies them into each player's `PlayerScripts` and characters with the place's own. It never runs them: a server's runtime has no local player. A client installs its own from its own build. `defaults::is_default(model, id)` says an instance is one of them, in a starter container or a copy: a `LocalScript` with a default's name and exactly its source. The server's replicator [skips](client-and-server.md#what-a-client-is-told) those, so the source of a default script is never sent; a place's own script, whatever its name, is told like any instance. Both sides read the same replicated starter containers, so both leave out the same defaults.

## Starting a client

The `Client` does this once the server has said which `Player` is its own, in `Client::start_scripts`, the one place that decides its runtime has a local player:

1. `defaults::install` on its copy of the tree, with every script, or without the control and camera scripts under `--fly`.
2. `starter::attach_defaults`.
3. `Runtime::start_client_scripts`.

## The control script

Bound to the render step at priority 100. Each frame it calls `Humanoid:Move(direction, true)` on the local player's character, so the walk is relative to the camera, and sets `Humanoid.Jump` while Space is down, so a held Space jumps again on landing.

| Key | Does |
|---|---|
| W, Up | Forward |
| S, Down | Back |
| A, D | Left, right |
| Space | Jump |

Opposite keys cancel. It does nothing while `Player.DevComputerMovementMode` is `Scriptable` or the `Humanoid`'s `Health` is zero.

## The camera script

Bound to the render step at priority 200. When it starts it sets the current camera's `CameraType` to `Custom`; from then on it moves the camera only while the type is `Custom`, and leaves the camera, the mouse and the character alone otherwise. For each new character it sets `CameraSubject` to the `Humanoid`.

- **What it follows.** For a `Humanoid`, the point 1.5 studs above the middle of its character's root part, moved by `Humanoid.CameraOffset`; for one whose `Health` is 0, the middle of the character's `Head`, which it follows down as the dead character [comes apart](players.md#health-and-death), and the root part once the head is gone; for a part, its position. The followed point closes on that at a rate, and jumps to it when it is more than 20 studs off. `Camera.Focus` is the followed point.
- **Where it is.** Behind the followed point by the zoom distance, along the way it looks: `CFrame.new(point) * CFrame.Angles(0, yaw, 0) * CFrame.Angles(pitch, 0, 0) * CFrame.new(0, 0, distance)`. Every new character is looked at from behind, at the pitch the camera starts with, as Studio does after a respawn; the zoom is kept.
- **Turning.** The mouse turns it while the right button is down, and the left and right arrows turn it. While the button is down `MouseBehavior` is `LockCurrentPosition`.
- **Zoom.** The wheel, or I and O, change the wanted distance, between `Player.CameraMinZoomDistance` and `CameraMaxZoomDistance`; the distance closes on it at a rate. `CameraMode` `LockFirstPerson` holds it at the nearest.
- **First person.** A wanted distance under 1 stud goes to the nearest allowed. Then `MouseBehavior` is `LockCenter`, the mouse turns the view with no button, and the character is turned the way the camera faces: the script sets `Humanoid.AutoRotate` false and writes the root part's `CFrame`.
- **Mouse lock.** Either Shift key switches it, unless `Player.DevEnableMouseLock` is false. It holds the mouse and turns the character as first person does, but not one that swims, from 1.75 studs to the right of the followed point. While it is on, `UserInputService.MouseIcon` is `placewright://cursors/mouse-lock`, a white ring and dot edged in dark that `placewright-scene` draws in `cursors`; first person alone keeps the arrow.
- **Hiding.** In first person, and whenever the camera is nearer than 1.5 studs, every part of the character gets `LocalTransparencyModifier` 1; 0 again afterwards.
- **What is in the way.** Unless `Player.DevCameraOcclusionMode` is `Invisicam`, one ray is cast with `Workspace:Raycast` from the followed point to 2 studs past the camera, through the character. A hit pulls the camera in at once, to 0.7 studs off the surface and no nearer the point than 0.5; it moves back out at the zoom's rate.

Every number is a choice for the feel pass:

| What | Value |
|---|---|
| Distance and pitch at the start | 12.5 studs, looking 15 degrees down |
| Pitch limit | 80 degrees up and down |
| Turn | 0.4 degrees a pixel, times `UserInputService.MouseDeltaSensitivity`; 120 degrees a second for an arrow |
| One notch of zoom | A fifth of the distance, and a stud at least |
| Rates | Zoom 12, following 60: each second closes all but `exp(-rate)` of the gap |

## The animation script

One copy runs in each character. It loads the [bundled clips](rig-and-animation.md#bundled-content), those of a body of six parts for an R6 character, through the `Humanoid`'s `Animator`, each from an `Animation` named after it, and plays them from `Humanoid.StateChanged`, `Humanoid.Running` and `Humanoid.Swimming`:

| Clip | Plays |
|---|---|
| idle | Always, under the others |
| walk | While on the ground and faster than 0.5 studs a second, at the speed divided by 16; fades over 0.15 seconds |
| jump | From entering `Jumping`, fading in over 0.1 seconds; it ends by itself |
| fall | From entering `Freefall`, fading in over 0.3 seconds under the jump |
| swim | While swimming faster than 2 studs a second, at the speed divided by 11.5; fades over 0.3 seconds |
| swimidle | While swimming slower than that; fades over 0.3 seconds |
| climb | While climbing, at the speed divided by 8; fades over 0.15 seconds |
| sit | While sitting; fades over 0.2 seconds |
| toolnone | While a tool with a handle is held, over the rest: the arm straight ahead |
| toolslash, toollunge | Once, when a `StringValue` named `toolanim` whose value is `Slash` or `Lunge` is put in the tool, as Roblox's own script does |

Where the `Humanoid`'s [`HumanoidDescription`](appearance.md#descriptions) names an animation, that one takes the place of the clip of its kind.

Any other state is the ground: jump and fall stop over 0.1 seconds, and a swim over 0.3. On entering `Swimming` only the fall stops: a jump out of the water is in it for a moment more, and plays to its end. `Humanoid.Died` stops them all over 0.2 seconds and nothing plays again.

## The tool bar

`DefaultTools` shows the player's tools in a row along the bottom of the screen, in the order they came: the image of `TextureId`, or the name. The keys 1 to 9 and 0, or a click on one, take it in the hand and put it away. The left mouse button uses the held tool while it is down, unless the interface takes the click or `ManualActivationOnly` is set, and Backspace drops it. `StarterGui:SetCoreGuiEnabled` with `Backpack` takes the bar and its keys away. Its look is our own.

## Names and health

`DefaultNames` puts a sign over the head of each character but the player's own: its `DisplayName`, or else the model's name, and a bar of its health. It looks ten times a second at who is near enough, by `DisplayDistanceType`, `NameDisplayDistance`, `HealthDisplayDistance`, `HealthDisplayType` and `NameOcclusion`, as documented.
