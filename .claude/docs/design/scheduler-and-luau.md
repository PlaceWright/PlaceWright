# The task scheduler and the Luau binding

Part of the [headless core design](../core-design.md): how scripts are resumed each step and how Luau reaches the tree.

## The task scheduler

`Scheduler<T>` in the core orders work; it does not know what a task is. The script crate uses it with Luau threads as `T`.

- Time is simulated. `step(dt)` advances it; nothing reads a clock. The host steps at a fixed rate (60 per second by default).
- Spawning is not the scheduler's business: the host resumes a spawned task at once, so there is nothing to order.
- `defer(task)`: runs at the next resumption point.
- `delay(seconds, task)` and `wait(seconds, task)`: run at the first step whose time is at or after the deadline. A wait of zero still waits one step.
- `cancel(handle)`.
- Tasks due at the same step run in the order they were scheduled, even when their deadlines differ.
- Due and deferred tasks are handed to the host one at a time, so a running task can cancel a later one in the same step.
- A chain of deferred tasks that keep deferring more runs 80 tasks in one resumption point and is then cut off; the rest wait for the next. The same limit caps rounds of signal flushing: a listener that fires its own signal again runs 80 times, and the events queued then are dropped. The host is told when either limit is hit.
- Negative or invalid seconds count as zero. An infinite wait is never due.

One step, in order:

1. Poll the [store services'](store-services.md) roles, which queues the threads their answers are for and the subscribed callbacks of each message; then advance time by `dt` and move the [tweens](tweens.md) to it.
2. Resume every waiting task that is due, with the time it actually waited.
3. Run the deferred queue, and flush deferred signals, until both are empty.
4. Call what `BindToAnimation` bound before the animations move on, and what `BindToSimulation` bound just before the simulation, each at its own rate and by priority. Fire the per-step signals on `RunService`, in this order: `PreSimulation(dt)`, `Stepped(time, dt)`, `PostSimulation(dt)`, `Heartbeat(dt)`.
5. Run the deferred queue and flush again until empty.

In step 4 the runtime also does the engine's own work of the step: animation before `PreSimulation`, and after `Stepped` the host's simulation, the placing of jointed parts and then [the server's step](players.md#one-step-of-the-server); see [one step of animation](rig-and-animation.md#one-step-of-animation). Step 3 and step 5 are the resumption points. Input and the render signals are not part of a step: they belong to [one frame](input-and-camera.md#one-frame).

## The Luau binding

One Luau state per `DataModel`. Scripts see instances, values and signals, and nothing of the host: no files, sockets, processes, environment or wall clock.

- **Globals:** every one Roblox documents for a game's scripts, listed in [the features](../features/scripts.md#globals-and-libraries), and a constructor table for each [data type](../features/data-types.md). The arithmetic of vectors and frames is listed under [value arithmetic](input-and-camera.md#value-arithmetic).
- **`require` and `loadstring`** are ours. `require` takes a ModuleScript or a path from the script that asks, runs the module once, and waits for one that yields; an asset id runs the `MainModule` of [the game's own model](game-models.md#in-a-running-game) of that id, on the server. `loadstring` is there when `ServerScriptService.LoadStringEnabled` is true, on the server alone.
- **Instances** are userdata. Indexing tries, in order: a property, a method, a signal, a child by name; otherwise the "not a valid member" error. Two references to one instance are equal.
- **Methods:** `FindFirstChild`, `FindFirstChildOfClass`, `FindFirstChildWhichIsA`, `FindFirstAncestor`, `FindFirstAncestorOfClass`, `FindFirstAncestorWhichIsA`, `WaitForChild`, `GetChildren`, `GetDescendants`, `IsA`, `IsDescendantOf`, `IsAncestorOf`, `GetFullName`, `Clone`, `Destroy`, `ClearAllChildren`, `GetPropertyChangedSignal`, the [attribute](#attributes) methods, and `GetService` on `game`; [the features](../features/instances.md) list the rest. A service's own methods and signals are found on that service only; see [input and the camera](input-and-camera.md). A `Humanoid`'s are under [the character](character.md#the-script-api-of-a-humanoid), and what parts and `Workspace` answer about the world is under [queries](physics.md#queries) and [touches](physics.md#touches). The store services' are under [the store services](store-services.md), and the `Terrain`'s under [terrain from a script](terrain.md#from-a-script).
- **`Clone`** leaves out what is not `Archivable` with everything under it, gives nil for an instance that is not itself, and points a reference from inside the copy at the copy. **Proposed:** a service and `game` raise `Workspace cannot be cloned`.
- **The utility services** are in [web services](web-services.md).
- **`RunService`:** `IsServer` is true unless the runtime follows a server, and `IsClient` is true when it does or when it has a local player. So a runtime that plays a whole game by itself is both (**Proposed**), and a shared module that asks `IsServer` first takes the server's way there. `IsStudio` is false and `IsRunning` true.
- **Signals** are userdata with `Connect`, `Once` and `Wait`. A connection has `Disconnect` and `Connected`.
- **Output** goes to a sink the host supplies, so the command prints it and tests capture it.
- **Sandbox:** Luau's sandbox mode is on, so the built-in libraries and globals are read-only. Each script runs in its own environment that reads through to them; `_G` is the one shared, writable table. A script's `Source` held as text is compiled when it starts; held as bytes it is the bytecode [the packager](../packager.md#baking) made, and is loaded as it is. Script code can load no bytecode: `loadstring` takes text alone.
- **Time:** the host may give the runtime the machine's time of day and a random seed, as the player and the server do. Without them `os.time`, `tick` and `DateTime.now` read the scheduler's simulated time and the seed is fixed, so a run is repeatable, which tests and the headless command rely on.
- **Nesting:** in immediate mode a listener that triggers another listener nests at most 16 deep; past that the call is deferred.
- **Errors** in a script or listener are reported to the sink with a traceback and stop that thread only.
- **Re-entrancy:** at the scheduler's limit of 80 the sink gets `Maximum re-entrancy depth (80) exceeded calling task.defer` for a chain of deferred threads, and for each dropped call of a listener `Maximum event re-entrancy depth exceeded for Part.Changed when calling anonymous function on line 7 in Workspace.Script`. That line names the instance's class, the signal, the function (or the line of an anonymous one) and the chunk, which is the script's full name.
- **Script timeout:** script code that runs for more than 10 seconds without yielding is stopped with `Script timeout: exhausted allowed execution time`, reported like any other error; other threads go on. The time is counted from the moment the host resumes a thread until control is back with the host, so a thread started or resumed by another shares its time. Once the time is up every further check fails, so `pcall` cannot keep the thread alive. The host supplies the clock and may change the limit; with no clock there is no limit. The check is Luau's interrupt, which runs at loop back-edges and calls, so one long call into a built-in library function is not cut short.

### Attributes

The tree keeps an instance's attributes as one property, `Attributes`, as place files and the wire carry them; scripts see them only through `GetAttribute`, `GetAttributes`, `SetAttribute`, `GetAttributeChangedSignal` and `AttributeChanged`. They hold a string, boolean, number, `Vector2`, `Vector3`, `CFrame`, `Color3`, `BrickColor`, `UDim`, `UDim2`, `Rect`, `NumberRange`, `NumberSequence`, `ColorSequence`, `Font` or enum item; any other type raises `Instance is not a supported attribute type`. A name is letters, digits, `.`, `-`, `/` and `_`, at most 100 characters, and does not start with `RBX`. Setting an equal value does nothing.

The signals fire for each attribute that changed, `AttributeChanged` with its name first, and `Changed` does not fire. An instance a script listens to is compared with what was last told when its attributes arrive from the server, and the signals fire for the ones that differ; there `Changed` fires too, with `Attributes`.

### Setting a property from a script

A set converts the value as the property's type needs:

| Property type | Accepts |
|---|---|
| Boolean | Any value, by its truthiness: `5`, `0` and `"x"` set true, nil sets false |
| Number | A number, or a string that reads as one (`"0.25"`). Any other string, a boolean or nil sets 0 and writes `value of type string cannot be converted to a number` to the sink as an error; the script carries on |
| String | A string, or a number written as Luau's `tostring` writes it (`0.30000000000000004`, `1e+21`) |
| Enum | An item of that enum, an item's name or an item's number. Otherwise `Unable to assign property Material. Invalid value "Nope" for enum Material` |
| `Parent` | An instance or nil. Otherwise `invalid argument #3 (Instance expected, got string)` |

Anything else raises the wrong-type error of the [tree](instance-tree.md#the-instance-tree).

`GetService` raises `'Nope' is not a valid Service name` for an unknown class and returns nil for a class that is not a service. A method's missing argument raises `Argument 1 missing or nil`, counted without the instance; a missing argument of a library function raises Luau's own `missing argument #1 to 'new' (string expected)`.

Scripts start when the place has loaded: every `Script` under `Workspace` or `ServerScriptService` whose `Enabled` is true (the property is `Disabled` in older files) and whose `RunContext` is not Client or Plugin, each in its own thread, with `script` set. Starting scripts, and running a chunk for the host, each end with a resumption point. `LocalScript`s, and scripts whose `RunContext` is Client, are [client scripts](client-scripts.md) and start another way. A `ModuleScript` runs once on first `require` and its result is cached.

### Starting and stopping

- A script starts when it is enabled and somewhere its kind runs, whether that is so at the start or comes to be so later: it is added, cloned in, moved in or enabled. A `Script` whose `RunContext` is Server also runs in `ReplicatedStorage`, and the older kind in a player's `Backpack`.
- It stops when it is disabled or destroyed, or its `RunContext` changes. One that moves to a place in the tree where its kind does not run stops too, as a tool's script does when the tool is put down; taken out of the tree without being destroyed, it goes on. Enabled again or moved back, it starts afresh.
- A script that stops has its waiting threads dropped and its connections ended. A thread or a function belongs to the script whose code it is, known by its environment.
- **Proposed:** what a `ModuleScript`'s own code started goes on when the script that required it stops, since others may share it.

### The log

`LogService` keeps the last 512 messages for `GetLogHistory` and fires `MessageOut` for each; `ScriptContext.Error` fires for an error in a script. **Proposed:** a message written by a listener of either is not told to them again, and there are at most 1,024 loggers.
