# The task scheduler and the Luau binding

Part of the [headless core design](../core-design.md): how scripts are resumed each step and how Luau reaches the tree.

## The task scheduler

`Scheduler<T>` in the core orders work; it does not know what a task is. The script crate uses it with Luau threads as `T`.

- Time is simulated. `step(dt)` advances it; nothing reads a clock. The host steps at a fixed rate (60 per second by default).
- Spawning is not the scheduler's business: the host resumes a spawned task at once, so there is nothing to order.
- `defer(task)`: runs at the next resumption point.
- `delay(seconds, task)` and `wait(seconds, task)`: run at the first step whose time is at or after the deadline. A wait of zero still waits one step. The time a wait returns is never less than it asked for, as Roblox documents, though the steps may add up to a hair less.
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

In step 4 the runtime also does the engine's own work of the step: animation before `PreSimulation`, and after `Stepped` the host's simulation, the placing of jointed parts and then [the server's step](players.md#one-step-of-the-server); see [one step of animation](rig-and-animation.md#one-step-of-animation). Step 3 and step 5 are the resumption points, and [parallel phases](parallel-luau.md#phases) are part of them. Input and the render signals are not part of a step: they belong to [one frame](input-and-camera.md#one-frame).

### A frame owed several steps

Physics steps 60 times a second whatever the frame rate. A frame, or a server's turn, that is owed several steps runs one step of the list above for all of them: the host calls `simulation::open(runtime, steps)`, `Runtime::simulate` once for each, and `simulation::close`.

- **Once for each 1/60 of a second:** `PreSimulation`, `Stepped`, what `BindToSimulation` bound, the simulation, the joints, `PostSimulation`, and between two of them a resumption point. The `dt` told is 1/60.
- **Once for all of them,** with a `dt` of all of them together: the threads that are due, tweens, `PreAnimation` and animation, the server's step, and `Heartbeat`, as Roblox fires it once a frame with the time the frame took. A game that gives its `Heartbeat` a share of each frame then spends that share once: told of each step, a frame that fell behind would run it several times over and stay behind.

`step_count` counts each 1/60 of a second.

Scripts are told of each step on purpose where Roblox documents that `PreSimulation`, `Stepped` and `PostSimulation` fire once a frame. A script that works out the springs of a car sets its forces there, and a force held for a frame of 4 steps or more throws a car on such springs over; our frames may owe several. Heard at each step, it drives the same at any frame rate. Forces that a script sets in `Heartbeat` are still held for the whole frame.

- A client's frame runs at most 4 steps (`MOST_STEPS` in `placewright-view`) and lets the rest it is owed go, so below 15 frames a second its game runs slow. Were it to run them all, each slow frame would make the next slower. **Proposed.**
- A joint an animation posed has that pose again before each of the steps, so a script that turns it further in `Stepped` does so once and not on top of itself.
- Where the host gives scripts turns, as the browser does, each of the steps gives them at least 8 ms (`PART_TURN`), and the engine's own simulating is not taken from the turn. If a step's scripts take longer than that once the turn is over, the steps that are left are let go: the game runs slow, and nothing is simulated with old forces. **Proposed.**

## The Luau binding

One Luau state per `DataModel`, in which each `Actor` has [an environment of its own](parallel-luau.md#actors). Scripts see instances, values and signals, and nothing of the host: no files, sockets, processes, environment or wall clock.

- **Globals:** every one Roblox documents for a game's scripts, listed in [the features](../features/scripts.md#globals-and-libraries), and a constructor table for each [data type](../features/data-types.md). The arithmetic of vectors and frames is listed under [value arithmetic](input-and-camera.md#value-arithmetic).
- **`require` and `loadstring`** are ours. `require` takes a ModuleScript or a path from the script that asks, runs the module once, and waits for one that yields; an asset id runs the `MainModule` of [the game's own model](game-models.md#in-a-running-game) of that id, on the server. `loadstring` is there when `ServerScriptService.LoadStringEnabled` is true, on the server alone.
- **Instances** are userdata. Indexing tries, in order: a property, a method, a signal, a child by name; otherwise the "not a valid member" error, or one that says the member [is not built](values-and-class-data.md#what-is-not-built). Two references to one instance are equal.
- **Methods:** `FindFirstChild`, `FindFirstChildOfClass`, `FindFirstChildWhichIsA`, `FindFirstAncestor`, `FindFirstAncestorOfClass`, `FindFirstAncestorWhichIsA`, `WaitForChild`, `GetChildren`, `GetDescendants`, `IsA`, `IsDescendantOf`, `IsAncestorOf`, `GetFullName`, `Clone`, `Destroy`, `ClearAllChildren`, `GetPropertyChangedSignal`, the [attribute](#attributes) methods, and `GetService` on `game`; [the features](../features/instances.md) list the rest. A service's own methods and signals are found on that service only; see [input and the camera](input-and-camera.md). A `Humanoid`'s are under [the character](character.md#the-script-api-of-a-humanoid), and what parts and `Workspace` answer about the world is under [queries](physics.md#queries) and [touches](physics.md#touches). The store services' are under [the store services](store-services.md), and the `Terrain`'s under [terrain from a script](terrain.md#from-a-script).
- **`Clone`** leaves out what is not `Archivable` with everything under it, gives nil for an instance that is not itself, and points a reference from inside the copy at the copy. **Proposed:** a service and `game` raise `Workspace cannot be cloned`.
- **The utility services** are in [web services](web-services.md).
- **`RunService`:** `IsServer` is true unless the runtime follows a server, and `IsClient` is true when it does or when it has a local player. So a runtime that plays a whole game by itself is both (**Proposed**), and a shared module that asks `IsServer` first takes the server's way there. `IsStudio` is false and `IsRunning` true.
- **Signals** are userdata with `Connect`, `ConnectParallel`, `Once` and `Wait`. A connection has `Disconnect` and `Connected`.
- **Output** goes to a sink the host supplies, so the command prints it and tests capture it. What the engine tells the developer and not the game, that a member is not built, goes to the sink and not to `LogService`.
- **Sandbox:** Luau's sandbox mode is on, so the built-in libraries and globals are read-only. Each script runs in its own environment that reads through to them; `_G` and `shared` are the writable tables that scripts share. A script's `Source` held as text is compiled when it starts; held as bytes it is the bytecode [the packager](../packager.md#baking) made, and is loaded as it is. Script code can load no bytecode: `loadstring` takes text alone.
- **Speed:** a script's environment is marked safe (`safeenv`), so Luau keeps what `math.floor` and the like name and calls its own functions straight. That holds only while nothing can change them: `loadstring`, `getfenv` and `setfenv` take the mark off the environment they give or reach, and the names that differ between environments (`_G`, `shared`, `script`) are told to the compiler as ones that can change and are absent from the globals. Text is compiled at level 1, and with the names of locals only for [breakpoints](dev-runner.md#breakpoints), which keeps every call in a traceback; what the packager bakes at level 2, which puts small functions in place of calls to them. Which classes have a method or a signal is looked up in tables made once. Every script is made into the processor's own code as it is loaded, on threads the host lends with `Runtime::make_code_with`, and is interpreted until that is done; its functions are given the code at the start of a later step (`runtime/native.rs`). The code is kept for the whole program under a hash of the bytecode, so a script that runs in several runtimes, or again in the next place, is made once. A runtime whose host lends no thread, and one in a browser, interprets everything. Text is compiled to bytecode first and loaded as that, so it is named the same way. The maker is Luau's own, called through a small C++ file, `script/native/codegen.cpp`, since `mlua` gives each runtime a store of its own and makes code only on the runtime's thread. Luau is built without its assertions: `.cargo/config.toml` sets the flag. Every call into the host makes and drops small values, so the player and the server take their memory from `mimalloc` and not from the system's heap, which on Windows costs more than the rest of such a call.
- **Quick functions:** what scripts do thousands of times a frame does not go through `mlua`: reading a property, a method or a child of an instance, `IsA`, `FindFirstChild` and their like, `GetAttribute`, setting the properties scripts set most, the fields, sums, commonest methods and constructors of values, and `os.clock`. `script/src/direct/` has a function for each that works straight on Luau's stack. It gives its result and `true`, or nothing for a call it does not know as plain, and the glue then calls the `mlua` function, which knows every case and words every error; what both do is one piece of code. Instances and values are therefore userdata of our own there, told apart by Luau's tags. What a name reads of a class is found out once and kept by class and name (`read_kind` in `instance/mod.rs`). A write goes this way only for the properties `PLAIN` lists there, for which setting is all there is to do: one that anything is done about besides must not be put in it. In a parallel phase no write does, nor in immediate mode one to an instance that someone listens to. A property that is worked out when it is read must have its name in `NAMES` in `instance/worked_out.rs`, or it reads as the tree has it; a test goes through every class for one that is missing.
- **Time:** the host may give the runtime the machine's time of day and a random seed, as the player and the server do. Without them `os.time`, `tick` and `DateTime.now` read the scheduler's simulated time and the seed is fixed, so a run is repeatable, which tests and the headless command rely on.
- **Nesting:** in immediate mode a listener that triggers another listener nests at most 10 deep, which is the limit Roblox documents for events that fire one another; the calls past it are dropped and reported, as at the limit of 80. **Proposed:** every listener counts, whichever signal it is of.
- **Errors** in a script or listener are reported to the sink with a traceback and stop that thread only.
- **Re-entrancy:** at the scheduler's limit of 80 the sink gets `Maximum re-entrancy depth (80) exceeded calling task.defer` for a chain of deferred threads, and for each dropped call of a listener `Maximum event re-entrancy depth exceeded for Part.Changed when calling anonymous function on line 7 in Workspace.Script`. That line names the instance's class, the signal, the function (or the line of an anonymous one) and the chunk, which is the script's full name.
- **A thread that fails** is closed at once, so the functions made in it keep its locals, as in Studio. `mlua` empties a failed thread's stack, and the next collection of garbage would else make those locals nil.
- **Script timeout:** script code that runs for more than 10 seconds without yielding is stopped with `Script timeout: exhausted allowed execution time`, reported like any other error; other threads go on. The time is counted from the moment the host resumes a thread until control is back with the host, so a thread started or resumed by another shares its time. Once the time is up every further check fails, so `pcall` cannot keep the thread alive. The host supplies the clock and may change the limit; with no clock there is no limit. The check is Luau's interrupt, which runs at loop back-edges and calls. A host beats it from a thread of its own: `Runtime::pulse` gives the `Pulse`, and `placewright_native::work::pulse` beats it every 4 ms, so a loop that runs between two beats asks nothing. Where no host beats it, as in a browser, a small function of our own is Luau's interrupt (`direct/pace.rs`): it counts back-edges and calls, reads the clock once in 1,024, and puts the real one in its place once the time is up. One long call into a built-in library function is not cut short. `Runtime::last_stop` gives where the script was, as what is reported may be of a promise's thread that waited for it.

### Turns

A browser runs scripts on the page's own thread, and a page that is held for long seems to have locked up. So a host may give scripts a turn in each frame: `Runtime::begin_turn(seconds)`, at the frame's start (`runtime/turns.rs`). Where the turn ends, the thread that runs is stopped where it is and everything else that was to run waits behind it, in order. While `Runtime::is_behind`, the host runs no step, takes nothing from the server and draws nothing; it only begins the next turn, which goes on from there. Once nothing waits it draws the frame that was cut short, before it begins another. To the scripts it is one long frame, so what they do and print is the same in turns of any length. A host that begins no turn never has a script stopped: the player, a game server and the headless command begin none. The one exception is a game that `dev` plays, whose scripts stop at [breakpoints](dev-runner.md#breakpoints) in the same way. **Proposed.**

- **How it stops one.** The interrupt of `direct/pace.rs` reads the clock once in 1,024 back-edges and calls, and yields the thread. Resumed with nothing, Luau goes on at the instruction it was at.
- **What can be stopped:** a thread the host resumed; one that such a thread resumed with `coroutine.resume` or `coroutine.wrap`, or started with `task.spawn`, however deep, together with all that wait for it; and a module that the host's own thread requires, whose askers then wait as for a module that yields. What another host function calls, such as a listener of an event fired from a script, a sort's comparison or a callback whose answer it needs, a module required inside a coroutine, and what runs in a metamethod go on to their end, however long the turn is over.
- **What is put off:** starting scripts, each listener's call, the threads a step resumes, render bindings, input events and remote events. The first of them in a turn runs however short the turn is, or a slow machine would never get on. A resumption point that was cut short goes on with the limits it had (`StepHost::is_held`).
- **The script timeout** counts a thread's time over all its turns.
- **What a script can tell** where it overruns a moment of the step: a `Heartbeat:Wait()` reached late catches the next one, and the simulation has run by the time late listeners of `PreSimulation` do.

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
