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

A copy is the whole subtree, and a reference inside it to an instance inside it points at the copy. A child is left out if the target already holds one of its name and class, so copying twice adds nothing. `copy_player_settings` and `copy_player_scripts` do their part alone, as plain functions of the tree.

Whoever decides the tree calls `attach`: a game server, for each player that joins. A client holds a copy of the server's tree, and what `attach` made there arrives with the rest. It calls `attach_defaults(model, player)` instead, which does steps 2 and 3 for the [default scripts](#the-default-scripts) alone, the one thing a server does not send. It puts them into a character once, so that one a script does away with stays away.

**Proposed:** the server fills each player's `PlayerScripts` and tells it to that player alone, so that one rule covers every starter container. Roblox's reference pages label `PlayerScripts` "Not Replicated", which suggests that there the client fills it.

`StarterGui` is copied by the client itself, with each new character: see [the interface](gui.md#startergui).

## The default scripts

Eleven `LocalScript`s and a `ModuleScript`, original Luau written against the script API of the [design](../core-design.md#topic-files), in `assets/scripts/` and compiled into the starter crate, which a game server and a client both link. Those that show something share `kit.luau`: colours, frames, discs, labels, rounded corners, whether a part of the core interface is on, and `CoreGui`, where they put what they show, so it is [over the game's own](gui.md#layers). The build puts it before a script on the script's own first line, so errors name the lines of the script's file, and no game sees it as a module. `placewright_starter::defaults::install(&mut DataModel, Wanted)` puts them into the place before any player's scripts are copied, and makes `StarterPlayer` and its two containers if the place lacks them:

| Script | File | Goes into | Left out when |
|---|---|---|---|
| `DefaultControl` | `control.luau` | `StarterPlayerScripts` | It holds a child named `PlayerModule`, `ControlScript` or `DefaultControl`, or `StarterPlayer.CreateDefaultPlayerModule` is false |
| `PlayerModule` | `player_module.luau` | `StarterPlayerScripts` | `DefaultControl` is |
| `DefaultCamera` | `camera.luau` | `StarterPlayerScripts` | The same, with `CameraScript` and `DefaultCamera` |
| `DefaultTools` | `tools.luau` | `StarterPlayerScripts` | It holds a child named `DefaultTools` |
| `DefaultSpeed` | `speed.luau` | `StarterPlayerScripts` | It holds a child named `DefaultSpeed` |
| `DefaultNames` | `names.luau` | `StarterPlayerScripts` | It holds a child named `DefaultNames` |
| `DefaultPlayerList` | `player_list.luau` | `StarterPlayerScripts` | It holds a child named `DefaultPlayerList` |
| `DefaultNotifications` | `notifications.luau` | `StarterPlayerScripts` | It holds a child named `DefaultNotifications` |
| `DefaultHealth` | `health.luau` | `StarterPlayerScripts` | It holds a child named `DefaultHealth` |
| `DefaultSelection` | `selection.luau` | `StarterPlayerScripts` | It holds a child named `DefaultSelection` |
| `Animate` | `animate.luau` | `StarterCharacterScripts` | It holds a child named `Animate` |
| `DefaultSounds` | `sounds.luau` | `StarterPlayerScripts` | It holds a child named `RbxCharacterSounds` or `DefaultSounds` |

So a place's own `PlayerModule`, `Animate` or `RbxCharacterSounds` replaces the default, as on Roblox, and so does an older place's `ControlScript` or `CameraScript`, each only its own; a place that names a script as ours replaces that one alone. `Wanted` lets the host leave any of them out. The sounds script gives every player's character [its sounds](sound.md#the-characters-sounds).

**Both sides carry a copy, and none crosses but [what a game changes](#what-a-server-script-changes-in-it).** A game server installs all of them when it starts, so its tree shows them where Studio does, and [`attach`](#the-starter-containers) copies them into each player's `PlayerScripts` and characters with the place's own. It never runs them: a server's runtime has no local player. A client installs its own from its own build. `defaults::is_default(model, id)` says an instance is one of them, in a starter container or a copy: one of a default's class and name and exactly its source. The server's replicator [skips](client-and-server.md#what-a-client-is-told) those, so the source of a default script is never sent, nor what is in one that is as it came; a place's own script, whatever its name, is told like any instance. Both sides read the same replicated starter containers, so both leave out the same defaults.

## Starting a client

The `Client` does this once the server has said which `Player` is its own, in `Client::start_scripts`, the one place that decides its runtime has a local player:

1. `defaults::install` on its copy of the tree, with every script, or without the control and camera scripts under `--fly`.
2. `starter::attach_defaults`.
3. `Runtime::start_client_scripts`.

## The control script

Bound to the render step at priority 100. Each frame it calls `Humanoid:Move` on the local player's character, relative to the camera, and sets `Humanoid.Jump` while a jump is held, so a held one jumps again on landing.

| | Walk | Jump |
|---|---|---|
| Keyboard | W, A, S, D, Up, Down | Space |
| Gamepad | Left stick; under 0.2 is still, and from there to the rim it goes from nothing to a full stride | A |
| Touch | The thumbstick | The button at the lower right |

- Keys and gamepads are bound through `ContextActionService` at `Medium` priority, by `Enum.PlayerActions` where there is one, and passed on. So a place that binds the same input and sinks it takes it from here.
- In a `VehicleSeat` the way is the vehicle's own, wherever the camera looks, and the right and left triggers drive it forwards and back.
- It does nothing while the movement mode is `Scriptable`, the `Humanoid`'s `Health` is zero, or the place turned the controls off: `require(PlayerScripts.PlayerModule):GetControls():Disable()`. `Enable` turns them on again and `GetMoveVector` says where the player asks to go. **Proposed.**

**The movement mode** is `DevTouchMovementMode` while `PreferredInput` is `Touch` and `DevComputerMovementMode` otherwise, or for `UserChoice` the one of `UserGameSettings`.

| Mode | Does |
|---|---|
| `DynamicThumbstick`, and `Default` on touch | The thumbstick comes up where a thumb comes down in the lower left: 0.4 of the width and 0.67 of the height |
| `Thumbstick` | It stays in its corner. **Proposed:** it looks as the dynamic one does at rest, and the pads as that with arrows |
| `Thumbpad`, `DPad` | A larger pad with arrows; `DPad` goes eight ways at full stride |
| `ClickToMove` | A click or a tap in the world is walked to along a [path](pathfinding.md), with its jumps. If the path is closed ahead, or after 1.5 seconds without getting nearer to its next point, another is looked for, three in all. With no path the character stays where it is |

The touch controls are a `ScreenGui` named `TouchGui` in `PlayerGui`. Where the screen's shorter side is 500 pixels or less the thumbstick is 74 pixels wide and the jump button 70, and otherwise 148 and 120. The dynamic thumbstick shows in its corner until it is first used; then only while a thumb is down, as a knob under it with a row of dots from where it came down. They show while touch is preferred, `GuiService.TouchControlsEnabled` is on and `UserInputService.ModalEnabled` is off. A thumb that walks into something low jumps over it if `AutoJumpEnabled`.

## The camera script

Bound to the render step at priority 200. When it starts it sets the current camera's `CameraType` to `Custom`; for each new character it sets `CameraSubject` to the `Humanoid`.

| `CameraType` | Does |
|---|---|
| `Custom` | The camera mode of the player, below |
| `Fixed`, `Scriptable` | Leaves the camera, the mouse and the character alone |
| `Follow`, `Orbital` | As the mode of that name |
| `Track` | Goes with the subject and does not turn |
| `Attach` | Turns with the subject |
| `Watch` | Stays where it is and looks at the subject |

The mode is `DevTouchCameraMode` on touch and `DevComputerCameraMode` otherwise: `Classic` turns only by hand; `Follow` also comes round behind a subject that walks sideways; `Orbital` keeps its height and goes round; `CameraToggle` has the right button switch turning on and off. `Default` is `Follow` on touch and `Classic` otherwise. **Proposed.**

- **What it follows.** For a `Humanoid`, the point 1.5 studs above the middle of its character's root part, moved by `Humanoid.CameraOffset`; for one whose `Health` is 0, the middle of the character's `Head`, which it follows down as the dead character [comes apart](players.md#health-and-death), and the root part once the head is gone; for a part, its position; for one that drives, a point above the seat, and the camera comes round behind the vehicle a second after the player last turned it. The followed point closes on that at a rate, taking it to have moved evenly while the frame lasted, so that it is as far behind what keeps its speed whatever each frame lasts; and it jumps to it when it is more than 20 studs off. `Camera.Focus` is the followed point.
- **Where it is.** Behind the followed point by the zoom distance, along the way it looks. Every new character is looked at from behind, at the pitch the camera starts with, as Studio does after a respawn; the zoom is kept.
- **Turning.** The mouse with the right button down, while `MouseBehavior` is `LockCurrentPosition`; the left and right arrows; a finger outside the thumbstick; two on a trackpad; the right stick.
- **Zoom.** The wheel, I and O, or a pinch change the wanted distance, between `Player.CameraMinZoomDistance` and `CameraMaxZoomDistance`; a press of the right stick goes through 0.5, 10 and 20 studs. `CameraMode` `LockFirstPerson` holds it at the nearest.
- **First person.** A wanted distance under 1 stud goes to the nearest allowed. Then `MouseBehavior` is `LockCenter`, the mouse turns the view with no button, and the character is turned the way the camera faces: the script sets `Humanoid.AutoRotate` false and writes the root part's `CFrame`.
- **Mouse lock.** Either Shift key switches it, unless `Player.DevEnableMouseLock` is false. It holds the mouse and turns the character as first person does, but not one that swims, from 1.75 studs to the right of the followed point. While it is on, `UserInputService.MouseIcon` is `placewright://cursors/mouse-lock`, a white ring and dot edged in dark that `placewright-scene` draws in `cursors`; in first person alone there is no pointer.
- **Hiding.** The character fades by `LocalTransparencyModifier` as the camera comes from 2.5 studs to 1.5, and is not drawn nearer, so nothing of it shows in first person. The script sets it each frame on every part and every `Decal` and `Texture` under the character, whatever its rig, and so on what it wears, but on nothing in a `Tool`; a shirt or trousers fade with the limb they are on. Only this player sees it so, and it still [casts its shadow](rendering.md#light-shadow-and-sky). Who drives a vehicle is hidden in first person alone.
- **What is in the way.** With `Zoom`, a ray from the followed point to 2 studs past the camera, through the character and what is clear or does not collide, pulls the camera in at once, to 0.7 studs off the surface and no nearer the point than 0.5; it moves back out at the zoom's rate. With `Invisicam`, what is in the way is made 0.75 see-through instead.

Every number is a choice for the feel pass, at the top of the script:

| What | Value |
|---|---|
| Distance and pitch at the start | 12.5 studs, looking 15 degrees down |
| Pitch limit | 80 degrees up and down |
| Turn | 0.4 degrees a pixel of the mouse, times `UserInputService.MouseDeltaSensitivity`; 0.35 a pixel of a finger; 120 degrees a second for an arrow; 200 across and 120 up and down for a stick |
| One notch of zoom | A fifth of the distance, and a stud at least |
| Rates | Zoom 12, following 100: each second closes all but `exp(-rate)` of the gap |

## The animation script

One copy runs in the player's own character. It loads the [bundled clips](rig-and-animation.md#bundled-content), those of a body of six parts for an R6 character, through the `Humanoid`'s `Animator`, each from [an `Animation` a game can find](#what-a-game-finds-in-it), and plays them from what the `Humanoid` tells. What is not marked Proposed is as Studio was measured to do.

**The body does one thing at a time.** One of these plays, and as it changes the one fades into the other:

| Clip | Plays | Fades in over |
|---|---|---|
| idle | While standing | 0.2 seconds |
| walk, run | While on the ground and faster than 0.75 studs a second, [the one, the other or both](#the-walk-and-the-run) by the speed | 0.2 |
| jump | From entering `Jumping`, for 0.31 seconds, whatever state comes next in the air or in water | 0.1 |
| fall | From entering `Freefall`, or after the jump | 0.2 |
| sit | While sitting | 0.5 |
| an [emote](#emotes) | While standing, once something asks for it | 0.1 |
| swim | While swimming faster than 2 studs a second, at the speed divided by 11.5 | 0.3, **Proposed** |
| swimidle | While swimming slower than that | 0.3, **Proposed** |
| climb | While climbing, at the speed divided by 8 | 0.15, **Proposed** |

**Two things go over it:**

- **A tool.** `toolnone`, the arm straight ahead, plays while a tool with a handle is held. A `StringValue` named `toolanim` put in the tool has it give way to `toolslash` for 0.35 seconds, or `toollunge` for 0.3, where its value is `Slash` or `Lunge`. The script takes the value out of the tool.
- **The mood**, on a head that holds a `FaceControls`: the `Animation` under `mood`, over and over. The description's `MoodAnimation` is put there. With `StaticFacialAnimation` the mood is held at its beginning, and the step that poses a rig lets nothing else move the controls of that face, on every side. **Proposed:** the beginning, since the reference says only "a static mood pose".

**Priorities.** All that the body does is `Core`, `toolnone` and the mood are `Idle`, and the slash and the lunge are `Action`. So whatever a game plays at `Idle` or above is seen over the body.

Where the `Humanoid`'s [`HumanoidDescription`](appearance.md#descriptions) names an animation, that one takes the place of the clip of its kind, until a description without it is applied. What a game put in the script itself stays.

Any other state is the ground. `Humanoid.Died` stops everything over 0.2 seconds and nothing plays again.

**By size.** The speed is divided by how large the character is, for the 0.75 and for the walk and the run: 1 + (`HipHeight` / 2 - 1) × `ScaleDampeningPercent`, or 1 without `AutomaticScalingEnabled`. **Proposed:** in a place with no `StarterCharacter` it is 2.191 in place of 2, which is what our own rig has, so that our walk fits the ground. An R6 character walks above 0.3 studs a second; in Studio it is somewhere between 0.2 and 0.5.

### Emotes

`PlayEmote`, the `BindableFunction` in the script, plays one. Everything that plays an emote goes through it, a game's own in a script of its own too:

| `PlayEmote:Invoke` is given | It answers |
|---|---|
| `wave`, `point`, `laugh`, `cheer`, `dance`, `dance2` or `dance3`; for R6 `dance1` in place of `dance` | `true` and the `AnimationTrack` |
| An `Animation`, for R15 | The same |
| Anything else | `false` |
| Anything while the character does not stand | Nothing at all |

- **How long.** The first four play once, and then the idle does. A dance goes on, and each time round one of its animations is chosen again, so another `AnimationId` comes in then and not at once. An `Animation` goes on if it is looped.
- **It ends** as the character walks, jumps or sits, and does not come back. Another emote takes its place. A script that stops its track leaves the character with nothing playing until it moves.
- **Everyone sees it,** as [any track](rig-and-animation.md#what-the-other-sides-see).
- **`Humanoid:PlayEmoteAsync(name)`** plays one of the `HumanoidDescription`'s, and answers whether it plays. A name that is not there is an error, one of the seven too, and so is a call on the server.
- **`/e` and `/emote`** in the chat take the seven first and then the description's, in capitals or not. An R6 character has only its seven, and `dance` is any of its three. The player is told where there is none of that name, or where one of the description's cannot play now; the metadata of those messages is as on Roblox, and the words are ours.

### The walk and the run

While every `Animation` of the walk and of the run has the same id, as ours do, that one plays as the walk, at the speed divided by 16. Where a game or a description made them differ:

- **By speed.** Up to 6.4 studs a second it walks, from 12.8 it runs, and between them it does both, the run's weight going up with the speed from 0 to 1 and the walk's down. Studio showed just that on an R15 character: weights of 0.91 and 0.09 at 7 studs a second, 0.45 and 0.55 at 10, 0.14 and 0.86 at 12. There both tracks always play, one of them with no weight; ours plays the other only while it has some.
- **At the pace of the ground.** A walk of a game's own plays as it was made at 6.4 studs a second and a run at 12.8, as in Studio, where a run at 16 plays at 1.25 times its speed. Ours, and the ids it stands for, do at 16.
- **In step.** One that joins the other starts as far through its stride. A stride of the two is as long as their shares of it make it, each as long as its authored speed times its length, and both take the same time over it, so they stay in step whatever the length of each. One still loading falls in when it has come. **Proposed:** that each loop of both is the same number of strides and starts with the same foot, which the clips of one bundle are made for.

**Proposed:** the same speeds for an R6 character.

### What a game finds in it

The script is named `Animate` and holds a `StringValue` for each state, with the `Animation`s that state plays, as Roblox's [guide to default animations](https://create.roblox.com/docs/animation/using) lays them out: `idle.Animation1` and `Animation2`, `walk.WalkAnim`, `run.RunAnim`, `jump.JumpAnim`, `fall.FallAnim`, `climb.ClimbAnim`, `swim.Swim`, `swimidle.SwimIdle`; and beside those `sit.SitAnim`, `toolnone.ToolNoneAnim`, `toolslash.ToolSlashAnim` and `toollunge.ToolLungeAnim`. The emotes are `wave.WaveAnim`, `point.PointAnim`, `laugh.LaughAnim`, `cheer.CheerAnim`, and `Animation1` to `Animation3` under each of `dance`, `dance2` and `dance3`. `mood.Animation1` names nothing until a description or a game does, and `pose.RthroIdlePose` is there and never plays. Beside them are `ScaleDampeningPercent`, a `NumberValue` of 1, and [`PlayEmote`](#emotes). `defaults::ANIMATIONS` lists them.

- **To know a track by.** `AnimationTrack.Animation` is the very instance in the script, so a game that wants the arm with a tool to swing with the walk stops the track whose `Animation` is under `toolnone` as `AnimationPlayed` tells of it. The script plays it once for a tool that comes to an empty hand, so it stays stopped.
- **To put another.** A new `AnimationId`, or an `Animation` put in a state's value, takes the place of what plays at once, fading over 0.1 seconds.
- **Several of one state** are chosen from by chance, by the number in the `Weight` of each, or 1; the idle is chosen again each time round. The idle's two weigh 9 and 1 and name the same clip, and so do a dance's three of 10 each.
- **Fewer.** One taken out gives way to those that are left, or to nothing.

The names, classes and weights are those a play-test in Studio shows. **Proposed:** an R6 character has all of them too. On Roblox its script has no emotes, mood, swim or tool moves in it, and plays its emotes all the same.

### What a server script changes in it

Roblox's guide changes the default animations from a server script, on `CharacterAdded`. What the server's scripts change in the copy of a player's character, at once or later, reaches every client, and that player's own plays it and tells the others [what plays](rig-and-animation.md#what-the-other-sides-see) as of any track.

- **As it came, nothing is told of it.** `Replicator::share` is given the default as the server installed it, and compares a character's copy with that when something in it is set, comes or goes.
- **Once it differs,** each client that has the character is told which of its own instances the server means, with `Change::Own`: the script, and each instance under it that is still there, by class and name. Then it is told what is another in them, what is new, and what is gone. That is about 2 KB, once for each character changed; the source is not sent. From then on the script is told of [like any instance](client-and-server.md#what-a-client-is-told), so `Enabled` and `Destroy` work too.
- **One copy.** The client may hear of it before it has put its own there, as when it joins. Then `starter::put_animate` puts it there first, and the client does not put another. So the script starts once, and where the change was made on `CharacterAdded`, with it already in place.
- **What the client changed itself stays** on the client, unless the server sets the same thing, as on Roblox.
- **A new character** has a new copy. What a server script changes in the default under `StarterCharacterScripts` is in every character that comes after, though the client's own container does not show it. In Studio that container holds no default.
- **Every client has one in every player's character,** put there from its own build, so a local script finds it and what the server changed in it. It costs no traffic until the server changes it. It runs in the client's own character alone, so nothing plays twice, and its `PlayEmote` answers there alone.

## What it looks like

The interface of these scripts matches Studio's, [measured from what it shows](../project-overview.md#follow-roblox-by-default). Sizes are in pixels before the display's scale, and stand with the colours at the top of each script. The words use the names of Roblox's fonts, so they are drawn with [our stand-ins](text.md) and may be a pixel or two wider.

## The tool bar

`DefaultTools` shows the player's tools in a row along the bottom of the screen: the image of `TextureId`, or the name. The keys 1 to 9 and 0, or a click on one, take it in the hand and put it away. The left mouse button uses the held tool while it is down, unless the interface takes the click or `ManualActivationOnly` is set, and Backspace drops it. `StarterGui:SetCoreGuiEnabled` with `Backpack` takes the bar and its keys away. A gamepad's L1 and R1 go through the row and its right trigger uses the held tool, and a tap in the world does as a click. A tool's `ToolTip` is shown over it while the mouse is on it.

- **Places.** A tool takes the first free of ten places and keeps its number when another goes; the row closes up over an empty one. The numbers do not show on a touch screen. **Proposed:** a screen too narrow for ten has as many as fit. On touch that is as many as fit between the thumbstick and the jump button, or, where fewer than five would, as on a phone held upright, the row is raised over them and has the screen's width.
- **The panel.** The backquote key opens a panel over the row with the tools that found no place, and all ten places show. A click takes a tool in the hand; one dragged over another changes places with it. The box at the top searches by name. The key again, or a click elsewhere, closes it.
- **By touch** a button with three dots at the end of the row opens and closes the panel, while there are tools without a place. A finger that rests 0.3 seconds on a tool in the panel drags it, and one that moves sooner scrolls. **Proposed:** the button and the rest.

## The speed display

`DefaultSpeed` shows how fast the `VehicleSeat` the player sits in goes, as a whole number, rounded down, and as a row of 36 marks that light up from yellow to red, all of them at its `MaxSpeed`, over the tool bar, while the seat's `HeadsUpDisplay` is on.

## The health bar

`DefaultHealth` shows a bar at the right of the top bar while the player's own character is hurt, green, yellow at half and red near nothing, which follows the `Humanoid`'s health. `StarterGui:SetCoreGuiEnabled` with `Health`, or `SetCore` with `TopbarEnabled`, takes it away.

## Names and health

`DefaultNames` puts a sign over the head of each character but the player's own: its `DisplayName`, or else the model's name, and a bar of its health, whose colour goes from red through yellow to green. The bar's top is 1.5 studs over the middle of the head, and its size on the screen does not change with distance. It looks ten times a second at who is near enough, by `DisplayDistanceType`, `NameDisplayDistance`, `HealthDisplayDistance`, `HealthDisplayType` and `NameOcclusion`, as documented.

## The list of players

`DefaultPlayerList` shows who is here at the top right: each `DisplayName`, and beside it what the player's `leaderstats` hold, a column for each `ValueBase` by its name.

- **Columns** go as the [public guide](https://create.roblox.com/docs/players/leaderboards) says: a stat with a `BoolValue` named `IsPrimary` that is true, then the higher `Priority`, then the one added first. The local player's own stats say which came first.
- **Teams.** Where `Teams` holds any, each heads its players in its `TeamColor`, with a dash in each column. Players on none come last, under `Neutral`, with the sum of their numbers.
- **Numbers** of up to six characters are shown whole, with commas. A longer one is cut, not rounded, to thousands, millions or billions with `K`, `M` or `B`: to a whole number from 100 up, and to one place below.
- **Size.** 165 pixels wide and 77 more for each stat, but it leaves 313 of the screen. It is 4 pixels under the top bar and 5 from the right.
- **It starts open,** with one player as with many, and stays so until it is closed.
- **Tab** closes and opens it, and so does a round button in the top bar, after the host's own buttons, so a list that was closed can be opened by mouse or finger. The cross in its corner closes it. `StarterGui:SetCoreGuiEnabled` with `PlayerList` takes the list and the button away, and neither Tab nor the button brings it back. So does `SetCore` with `TopbarEnabled`, which takes away the tool bar too. The button is 12 pixels from the edge where nothing is before it in the bar. While it is shown, what the bar leaves the game (`GuiService.TopbarInset`, `TopbarSafeInsets`) begins 4 pixels after it: the script says how much it takes with `SetCore("PlaceWrightPlayerListButton")`, a name of our own (**Proposed**), and says 0 when the list is taken away. In Roblox the list is opened from a menu in the bar, whose button takes as much of it.
- **`PlayerListConfiguration`,** in the service `CoreGuiConfiguration`, does the same as properties: `Enabled` takes the list away, and `Open` opens and closes it and follows Tab, the button and the cross. Each side has its own, which is not replicated (**Proposed**).
- **A game without it.** With [`options.player-list`](../packager.md#the-project-file) false the script is not installed, on the server or on any client, so there is no list, no button, and nothing for Tab to do. `GetCoreGuiEnabled` with `PlayerList` gives false, whatever a script sets.
- **It listens and does not look:** a change marks the list, which is brought up to date at most ten times a second, and only the texts and places that differ are set. A frame makes 12 labels and looks through 10 players' stats at most, and the next goes on, so 50 players joining at once are listed over some 20 frames. Closed, it does nothing. With a stat of 50 players changing every frame, an update takes about 3 ms in a release build, which `how_long_a_frame_takes_with_fifty_players` measures.

**Proposed,** since neither a public page nor Studio with one player says: rows go by the first column, the greatest number first, then text, then players without it, then who joined first; four columns at most;  teams keep the order of `Teams`; it is at most half the screen high; and the list starts closed on a touch screen whose shorter side is 500 pixels or less.

## Notifications

`DefaultNotifications` shows what `StarterGui:SetCore("SendNotification")` is given: a card at the bottom right with a title, a text, an icon and up to two buttons. Three show at once and the rest wait. Each goes after its `Duration`, 5 seconds if not given, or as a button is pressed, which calls the `Callback` with the button's text. The runtime keeps up to 100 until the script takes them with `GetCore("PlaceWrightNotifications")`, a name of our own (**Proposed**). `Runtime::notify` shows one of the engine's own, such as a host's announcement: its card, marked `PlaceWrightWhole`, grows to show all of its text. A game's own script of the name replaces it.

## What is selected

`DefaultSelection` shows where `GuiService.SelectedObject` is: a white outline with a blue glow round it, or the object's own `SelectionImageObject` or `PlayerGui`'s, gliding from one to the next. **Proposed:** an image whose `Archivable` is false cannot be copied, so the outline shows in its place; the public documentation does not say what Roblox does. What the selection does is [the interface's](gui.md#the-selection). It also draws the [gamepad's pointer](gui.md#the-gamepads-pointer) while there is one.
