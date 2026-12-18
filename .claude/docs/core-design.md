# The headless core: design

This is the design of the headless core, built in [M3](roadmap.md#m3-headless-core-m). It states the interfaces the crates share, so that each can be built and tested on its own.

## Section map

1. [Crates](#crates)
2. [Values](#values)
3. [Class data](#class-data)
4. [The instance tree](#the-instance-tree)
5. [Signals](#signals)
6. [Observed event order](#observed-event-order)
7. [The task scheduler](#the-task-scheduler)
8. [The Luau binding](#the-luau-binding)
9. [Place loading](#place-loading)
10. [The command](#the-command)
11. [Rendering and the player](#rendering-and-the-player)
12. [Physics](#physics)
13. [The character](#the-character)
14. [The rig and animation](#the-rig-and-animation)
15. [Players, spawning and respawning](#players-spawning-and-respawning)
16. [Input and the camera](#input-and-the-camera)
17. [Client scripts and the defaults](#client-scripts-and-the-defaults)
18. [The transport](#the-transport)
19. [The roles](#the-roles)
20. [Client and server](#client-and-server)
21. [To verify](#to-verify)
22. [Known gaps](#known-gaps)

## Crates

| Crate | Depends on | Client-safe |
|---|---|---|
| `placewright-core` | Nothing of ours, and nothing from `rbx-dom` | Yes |
| `placewright-classdata` | core, `rbx_reflection_database`, `rbx_types` | Yes |
| `placewright-script` | core, rig, players, `mlua` with the `luau` feature | Yes |
| `placewright-place` | core, classdata, rig, `rbx_dom_weak`, `rbx_binary`, `rbx_xml` | No |
| `placewright-render` | `wgpu` | Yes |
| `placewright-scene` | core, render, pack | Yes |
| `placewright-physics` | core, `rapier3d` | Yes |
| `placewright-character` | core, physics | Yes |
| `placewright-rig` | core | Yes |
| `placewright-starter` | core | Yes |
| `placewright-players` | core, rig | Yes |
| `placewright-transport` | `crc32fast`; for `wasm32` only, `wasm-bindgen`, `wasm-bindgen-futures` and `js-sys` | Yes |
| `placewright-quic` | transport, `quinn`, `wtransport`, `rustls`, `rcgen`, `ring`, `tokio` | No |
| `placewright-replication` | core, transport | Yes |
| `placewright-pack` | `sha2`, `miniz_oxide`, `png` | Yes |
| `placewright-assets` | core, classdata, render, scene, rig, replication, pack | No |
| `placewright-roles` | Nothing | Yes |
| `placewright-store` | roles, login, `sqlx` with SQLite, `tokio`, `getrandom` | No |
| `placewright-ticket` | roles, transport, `ed25519-dalek`, `getrandom` | No |
| `placewright-login` | roles, transport, `ed25519-dalek` without `rand_core` | Yes |
| `placewright-identity` | roles, login, `getrandom` | No |
| `placewright-cli` | core, classdata, script, place, physics, character, roles, pack, assets | No |
| `placewright-http` | roles, login, `rustls`, `rustls-webpki`, `rcgen`, `serde`, `serde_json` | No |
| `placewright-simulation` | core, script, physics, character | Yes |
| `placewright-client` | core, classdata, script, character, players, starter, transport, replication, roles, simulation | Yes |
| `placewright-browser` | core, client, render, scene, script, simulation, transport, pack, rig, roles, `wgpu`, `wasm-bindgen`, `wasm-bindgen-futures`, `js-sys`, `web-sys`; for `wasm32` alone, and empty for any other target | Yes |
| `placewright-server` | core, classdata, script, place, physics, character, simulation, starter, transport, replication, roles, store, ticket, quic, http, login, identity, `axum`, `tokio`, `tokio-rustls`, `ctrlc`. Never render, scene, `wgpu` or `winit`; `scripts/check.sh` fails if they reach it | No |
| `placewright-player` | core, classdata, script, place, render, scene, physics, character, players, starter, transport, replication, roles, store, ticket, server, client, quic, http, login, pack, assets, `winit`, `png` | No |

The core owns its value type, its class data structures and its tree. `rbx-dom` types stop at the classdata and place crates, which convert them. That keeps the core ours: its values can gain a wire format for replication without waiting on another project.

Each game and each side of it is single-threaded. Shared state is `Rc<RefCell<..>>`; nothing needs `Send`. A game server and a client share none of it, and the player runs each server on a thread of its own; see [client and server](#client-and-server).

## Values

`placewright_core::Value` is one enum for every property value, signal argument and method argument.

| Variant | Holds |
|---|---|
| `Nil` | Nothing |
| `Bool` | `bool` |
| `Int` | `i64` (covers the 32-bit and 64-bit integer properties) |
| `Number` | `f64` (covers the 32-bit and 64-bit float properties) |
| `String` | `Rc<str>` |
| `Bytes` | `Rc<[u8]>`, for binary strings and blobs the core does not decode |
| `Vector2`, `Vector3` | `[f32; 2]`, `[f32; 3]` |
| `CFrame` | Position `[f32; 3]` and a row-major 3 by 3 rotation |
| `Color3` | `[f32; 3]`, each 0 to 1. Byte colours in files convert to this |
| `Enum` | The enum's name and the item's number |
| `Instance` | `Option<InstanceId>` |
| `UDim`, `UDim2` | Scale and offset |
| `NumberRange`, `Rect` | Plain numbers |
| `NumberSequence`, `ColorSequence` | Keypoint lists |
| `Content` | A URI string, or none |
| `Font` | Family, weight, style |
| `PhysicalProperties` | Default, or the custom numbers |
| `Other` | A type name and an opaque payload, for any type not listed. It loads and round-trips but scripts cannot use it |

`Value::type_name()` gives the script-facing type name (`"number"`, `"Vector3"`, `"Instance"`). Values compare with `==`; a property set to an equal value changes nothing and fires nothing.

## Class data

`ClassDb` is plain data in the core, filled by the classdata crate from `rbx-dom`'s bundled reflection database. Tests build small ones by hand through `ClassDb::builder()`.

Per class: name, superclass, tags (service, not creatable, deprecated), and its own properties. Per property: script name, value type, default value if known, and tags (read-only, not scriptable, hidden, deprecated, does not serialise). Per enum: name and items (name and number).

Lookups walk the superclass chain: `class(name)`, `is_a(class, ancestor)`, `property(class, name)`, `default(class, name)`, `enum_item(enum, name_or_number)`.

### Linked properties

Some properties are views of another: they hold no value of their own. A `PropertyLink` on a class names the **stored** property, its **views** (each a name, a function that reads the view from the stored value, and one that gives the new stored value when the view is set), the ordered list of properties whose change signals **fire** when the value changes, and optionally a function that **normalises** a value assigned to the stored property. `link(class, name)` finds the link a property takes part in, walking the superclass chain, so a subclass inherits its superclass's links.

The core only runs links; it names no class. The classdata crate registers them:

| Class | Stored | Views | Fires, in order |
|---|---|---|---|
| `BasePart` | `CFrame` | `Position`, `Orientation`, `Rotation` | `CFrame`, `Position`, `Orientation`, `Rotation` |
| `Lighting` | `TimeOfDay` | `ClockTime` | `TimeOfDay`, `ClockTime` |
| Any class with a content-id property that files store as a `Content` | The `Content` property (`TextureContent`, `SkyboxBackContent`) | The content id, as a string (`Texture`, `SkyboxBk`) | The `Content` property, then the content id |

The content pairs come from the migrations in the reflection database, which is every pair it describes; the other two links and every firing order are listed by hand from observed behaviour, because the database does not describe them.

- `Orientation` is the rotation's angles in degrees applied Z, then X, then Y; `Rotation` is its angles applied Z, then Y, then X. Setting either keeps the position; setting `Position` keeps the rotation. The maths is on the core's `CFrame`.
- `ClockTime` is the hours after midnight as a 32-bit float; `TimeOfDay` is `HH:MM:SS`. A time is kept to the whole second. A `ClockTime` outside the day is midnight: 25.5, 24 and -1 read back as 0. A `TimeOfDay` past the day wraps round: `30:00:00` reads back as `06:00:00`. Text that is not a time changes nothing; Studio raises `bad lexical cast: source type value could not be interpreted as target`.
- A view has no default; it reads the stored property's default.

The database has no methods or events. Those are listed by hand in the script crate for now and will come from the public API dump when the script API widens.

### What the database leaves out

Two more things are listed by hand in the classdata crate, from observed behaviour:

- **Defaults of properties files do not store.** The database learns defaults from saved files, so it has none for `UserInputService.MouseBehavior` (Default), `MouseIconEnabled`, `MouseEnabled` and `KeyboardEnabled` (true), `MouseIcon` (empty), `MouseDeltaSensitivity` (1) and `Camera.ViewportSize` (1, 1), nor for `Humanoid.Health` (100), `Jump`, `Sit` and `PlatformStand` (false), `MoveDirection` and `WalkToPoint` (zero) and `FloorMaterial` (Air), nor for `Motor6D.Transform` (no turn and no move) and `Animation.AnimationId` (empty).
- **Older names of enum items.** The database lists an item under its current name only. `Enum.KeyCode.Unknown` finds the item numbered 0, which reads back as `Enum.KeyCode.None`, as in Studio.

## The instance tree

`DataModel` owns every instance in an arena. `InstanceId` is an index plus a generation, so a stale id is detected and never aliases a new instance. Ids are meaningful only inside one `DataModel`.

An instance holds its class name, its `Name`, its parent, its children in insertion order, and only the properties that were explicitly set. Reading an unset property returns the class default. A [view](#linked-properties) is never held: reading one reads the stored property, and setting one sets it.

The root is the `DataModel` instance itself (`game`). It cannot be destroyed or reparented and is left out of full names. Services are its children and are found by class.

| Operation | Behaviour |
|---|---|
| `create(class)` | Fails for an unknown class or one that is not creatable. The new instance has no parent. `create_unchecked` skips the creatable check, for the loader |
| `create_service(class)` | For the loader and `GetService`: creates a service under the root, or returns the existing one |
| `get(id, property)` | Fails with "`X` is not a valid member of `Class` \"`Full.Name`\"" for an unknown property. An unset property with no known default reads as nil |
| `set(id, property, value)` | Same failure for unknown; fails for read-only ("Unable to assign property `X`. Property is read only") and for a wrong type ("Unable to assign property `X`. `Vector3` expected, got `number`"). An integer is accepted where a number is wanted, a number where an integer or a string is wanted, nil for an instance reference, and a string for content; the binding accepts [more](#setting-a-property-from-a-script). Equal value: no change, no event. `set_unchecked` stores any value under any name, for the loader |
| `set_parent(id, parent)` | Fails if the parent is the instance itself, if it would create a cycle, or if the instance is destroyed (its parent is locked) |
| `destroy(id)` | Fires `Destroying`, sets the parent to nothing and locks it, then destroys each child the same way. Only the parent is locked: the other properties of a destroyed instance can still be read and set. Listeners still receive the events of the destruction itself; after those are queued, every connection in the destroyed subtree is disconnected. The id stays valid until `release(id)` frees it |
| `children`, `descendants`, `find_first_child`, `find_first_child_of_class`, `full_name`, `is_a`, `is_descendant_of`, `service` | As the script API of the same name |

`Name` and `Parent` are handled as properties by `get` and `set` too, so the binding has one path.

**The journal.** After `record_changes()` the tree keeps a list of what changed, in order, until `take_changes()` empties it: `Property { id, property }` for each stored property that took another value, `Name` among them, and `Parent { id }` for each instance that went under another parent or under none. Destroying records every instance of the subtree. An entry says what changed and not what to; whoever takes the journal reads the tree as it is by then. It is below signals: a change is recorded however it was made, [quietly](#keeping-it-in-step-with-the-tree) too, and no listener runs. A tree that was never asked keeps none. [Replication](#what-a-client-is-told) is its one user. `set_value(id, property)` reads a stored value by the name the journal gives.

## Signals

The core never calls a listener. A change **queues** events; the host takes them out and calls the listeners while holding no borrow of the `DataModel`. That is what lets a listener written in Luau read and change the tree.

- `connect(id, signal, listener) -> ConnectionId`, `disconnect(connection)`, `is_connected(connection)`.
- `Listener` is `Rc<dyn Fn(&[Value])>`.
- `Signal` is one of: `Changed`, `PropertyChanged(name)`, `ChildAdded`, `ChildRemoved`, `DescendantAdded`, `DescendantRemoving`, `AncestryChanged`, `Destroying`, or `Named(name)` for signals a service fires itself, such as the scheduler's per-step signal.
- `fire(id, signal, args)` queues one call per listener connected **at that moment**, in connection order.
- `take_pending() -> Vec<PendingCall>` empties the queue. A `PendingCall` carries the connection, the listener and the arguments. The host skips a call whose connection has since been disconnected.
- `flush(&Rc<RefCell<DataModel>>)` is the helper that does this in a loop until the queue is empty. After 80 rounds it drops what is left and returns an error, so two listeners cannot ping-pong for ever.

### Deferred and immediate

Both modes are supported. Which one applies is read from `Workspace.SignalBehavior`: Immediate means immediate; Deferred and AncestryDeferred mean deferred. The Baseplate is Deferred.

- **Deferred:** the queue is flushed at the scheduler's resumption points, never in the middle of the code that caused the event.
- **Immediate:** the binding flushes after every script call that changed the tree, so listeners run before that call returns to the script.

The core is the same in both. Only when the host flushes differs.

## Observed event order

It is the order Studio 0.751 produced, measured by connecting to every signal on a small tree and recording the calls.

Setting `C.Parent` from nothing to `B`, where `C` has a child `D` and `B` is under `A`:

1. `DescendantAdded` for each added instance, parents before children (`C`, then `D`); for each, on every new ancestor from the nearest outward (`B`, then `A`).
2. `ChildAdded(C)` on `B`.
3. `AncestryChanged(C, B)` on the descendants first, deepest first (`D`), then on `C`.
4. `Changed("Parent")` on `C`, then its `PropertyChanged("Parent")`.

Removing (`C.Parent = nil`) mirrors it: `DescendantRemoving` in the same order as step 1, `ChildRemoved(C)` on the old parent, `AncestryChanged(C, nil)`, then the two property signals.

Moving between two parents: `DescendantRemoving` only on ancestors that are lost, `ChildRemoved` on the old parent, `DescendantAdded` on ancestors that are gained, `ChildAdded` on the new parent, then `AncestryChanged` and the property signals. An ancestor common to both sees neither a removing nor an added.

`Destroy`: `Destroying` on the instance, then the removal sequence above, then each child in turn: its `Destroying`, its removal from its parent, its property signals.

A property set: `Changed(name)` then `PropertyChanged(name)`. Setting the same value fires nothing.

A [linked property](#linked-properties) set: the same pair for each property the link fires, in the link's order, whichever of them was set. Setting `Position` fires for `CFrame`, `Position`, `Orientation`, then `Rotation`; setting `ClockTime` fires for `TimeOfDay`, then `ClockTime`; setting `Texture` fires for `TextureContent`, then `Texture`. Studio also fires `AssemblyCenterOfMass` between `Position` and `Orientation`; that belongs to physics and is not fired here.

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

1. Advance time by `dt`.
2. Resume every waiting task that is due, with the time it actually waited.
3. Run the deferred queue, and flush deferred signals, until both are empty.
4. Fire the per-step signals on `RunService`, in this order: `PreSimulation(dt)`, `Stepped(time, dt)`, `PostSimulation(dt)`, `Heartbeat(dt)`.
5. Run the deferred queue and flush again until empty.

In step 4 the runtime also does the engine's own work of the step: animation before `PreSimulation`, and after `Stepped` the host's simulation, the placing of jointed parts and then [the server's step](#one-step-of-the-server); see [one step of animation](#one-step-of-animation). Step 3 and step 5 are the resumption points. Input and the render signals are not part of a step: they belong to [one frame](#one-frame).

## The Luau binding

One Luau state per `DataModel`. Scripts see instances, values and signals, and nothing of the host: no files, sockets, processes, environment or wall clock.

- **Globals:** `game`, `workspace`, `Instance.new`, `Enum`, `task` (`wait`, `spawn`, `defer`, `delay`, `cancel`), `wait`, `print`, `warn`, `typeof`, `require` for ModuleScripts only, and constructors for `Vector3`, `Vector2`, `Color3` (`new`, `fromRGB`), `CFrame`, `UDim`, `UDim2`, and `RaycastParams.new`. The arithmetic of vectors and frames is listed under [value arithmetic](#value-arithmetic).
- **Removed:** `loadstring` and the built-in `require`.
- **Instances** are userdata. Indexing tries, in order: a property, a method, a signal, a child by name; otherwise the "not a valid member" error. Two references to one instance are equal.
- **Methods:** `FindFirstChild`, `FindFirstChildOfClass`, `WaitForChild`, `GetChildren`, `GetDescendants`, `IsA`, `IsDescendantOf`, `GetFullName`, `Destroy`, `GetPropertyChangedSignal`, and `GetService` on `game`. A service's own methods and signals are found on that service only; see [input and the camera](#input-and-the-camera). A `Humanoid`'s are under [the character](#the-script-api-of-a-humanoid), and `Workspace:Raycast` is under [ray casts from scripts](#ray-casts-from-scripts).
- **Signals** are userdata with `Connect`, `Once` and `Wait`. A connection has `Disconnect` and `Connected`.
- **Output** goes to a sink the host supplies, so the command prints it and tests capture it.
- **Sandbox:** Luau's sandbox mode is on, so the built-in libraries and globals are read-only. Each script runs in its own environment that reads through to them; `_G` is the one shared, writable table. Scripts load as text only, never as bytecode.
- **Time:** `os.clock` and `os.time` read the scheduler's simulated time, and the random seed is fixed at start, so a run is repeatable.
- **Nesting:** in immediate mode a listener that triggers another listener nests at most 16 deep; past that the call is deferred.
- **Errors** in a script or listener are reported to the sink with a traceback and stop that thread only.
- **Re-entrancy:** at the scheduler's limit of 80 the sink gets `Maximum re-entrancy depth (80) exceeded calling task.defer` for a chain of deferred threads, and for each dropped call of a listener `Maximum event re-entrancy depth exceeded for Part.Changed when calling anonymous function on line 7 in Workspace.Script`. That line names the instance's class, the signal, the function (or the line of an anonymous one) and the chunk, which is the script's full name.
- **Script timeout:** script code that runs for more than 10 seconds without yielding is stopped with `Script timeout: exhausted allowed execution time`, reported like any other error; other threads go on. The time is counted from the moment the host resumes a thread until control is back with the host, so a thread started or resumed by another shares its time. Once the time is up every further check fails, so `pcall` cannot keep the thread alive. The host supplies the clock and may change the limit; with no clock there is no limit. The check is Luau's interrupt, which runs at loop back-edges and calls, so one long call into a built-in library function is not cut short.

### Setting a property from a script

A set converts the value as the property's type needs:

| Property type | Accepts |
|---|---|
| Boolean | Any value, by its truthiness: `5`, `0` and `"x"` set true, nil sets false |
| Number | A number, or a string that reads as one (`"0.25"`). Any other string, a boolean or nil sets 0 and writes `value of type string cannot be converted to a number` to the sink as an error; the script carries on |
| String | A string, or a number written as Luau's `tostring` writes it (`0.30000000000000004`, `1e+21`) |
| Enum | An item of that enum, an item's name or an item's number. Otherwise `Unable to assign property Material. Invalid value "Nope" for enum Material` |
| `Parent` | An instance or nil. Otherwise `invalid argument #3 (Instance expected, got string)` |

Anything else raises the wrong-type error of the [tree](#the-instance-tree).

`GetService` raises `'Nope' is not a valid Service name` for an unknown class and returns nil for a class that is not a service. A method's missing argument raises `Argument 1 missing or nil`, counted without the instance; a missing argument of a library function raises Luau's own `missing argument #1 to 'new' (string expected)`.

Scripts start when the place has loaded: every `Script` under `Workspace` or `ServerScriptService` whose `Enabled` is true (the property is `Disabled` in older files) and whose `RunContext` is not Client or Plugin, each in its own thread, with `script` set. Starting scripts, and running a chunk for the host, each end with a resumption point. `LocalScript`s, and scripts whose `RunContext` is Client, are [client scripts](#client-scripts-and-the-defaults) and start another way. A `ModuleScript` runs once on first `require` and its result is cached.

## Place loading

`placewright_place::load(bytes, &ClassDb) -> Result<DataModel>` takes bytes and detects the format. It uses the bundled reflection database explicitly.

- Top-level instances become services, matched by class. Anything that is not a known service class is skipped, which covers `PluginToolbar` and `FilteredSelection`. The Baseplate loads as 84 instances from either format. Service order can differ between the two formats; nothing else does.
- A [view](#linked-properties) in a file sets the property it is a view of, so only the stored one is held: `TextureContent`, never `Texture`. Where a file states both, the stored one wins.
- The readers are built with the feature that forces the bundled database, because by default they consult the machine before any database can be passed in.
- A truncated or corrupted file returns an error; see [known gaps](#known-gaps) for the limit of that.
- Properties are stored under their script names. Unknown properties are kept as `Other` in both formats.
- Per-instance bookkeeping (`UniqueId`, `HistoryId`, `SourceAssetId`, `Capabilities`, `DefinesCapabilities`, `SerializedOverrides`) is dropped.
- References are resolved to `InstanceId`s after every instance exists.
- The result is deterministic: children keep file order.

The same crate reads animations saved from Studio; see [animations from Studio](#animations-from-studio).

## The command

`placewright tree <place>` prints the instance tree: class, name, and with `--properties` every explicitly set property, sorted. Views are not listed; the properties that hold their values are.

`placewright run <place> [--script <file.luau>]... [--steps N] [--timeout <seconds>] [--animation <id>=<file>]...` loads the place, starts its scripts, has [the player join](#joining), runs the given scripts, steps the scheduler N times at 60 steps per simulated second (60 by default) and prints the output. Each step simulates [physics](#physics) and [the characters](#the-character), as the player does. `print` goes to standard output, warnings and errors to standard error, and the command fails if anything was written as an error. `--timeout` sets the script timeout, measured on the machine's clock; 0 means no limit. Each `--animation` reads an [animation from Studio](#animations-from-studio) and makes it loadable under the id, as `--animation rbxassetid://123=walk.rbxm`.

## Rendering and the player

`placewright-render` holds the `Renderer` trait: `resize`, `set_image(name, &Image)`, `render(&Frame)`, `capture(&Frame)` and `description`. `WgpuRenderer` is the one implementation. It takes a surface target and a size, never a window type, so the same code serves a native window and a browser canvas, and it is made asynchronously because a browser cannot block. The renderer knows nothing of instances, and the core knows nothing of drawing.

### The frame

A `Frame` is plain data describing one picture, with no `wgpu` type in it. Space is right-handed with Y up, in studs. Colours cross the interface in sRGB, as a script writes them.

| Part of a frame | Holds |
|---|---|
| `clear` | The colour behind everything, where there is no sky image |
| `camera` | A `Transform` and the vertical field of view in degrees, as `Camera.CFrame` and `Camera.FieldOfView`. The camera looks along its own -Z. The field of view is held to 1 to 120 |
| `lighting` | The directions towards the sun and the moon, and the `Lighting` properties as a script writes them: `Brightness`, `Ambient`, `OutdoorAmbient`, `ColorShift_Top`, `ColorShift_Bottom`, `GlobalShadows`, `ShadowSoftness`, `ExposureCompensation`, `EnvironmentDiffuseScale` and `EnvironmentSpecularScale`; an optional `Atmosphere` and an optional `Sky` |
| The lighting's `sky` | The names of the six face images and of the sun and moon images, the angular sizes in degrees, `StarCount` and `CelestialBodiesShown` |
| `blocks` | Each a `Transform` for the centre and turn, a size, a `Shape`, a bevel radius in studs, a colour, a transparency, whether it casts a shadow, a `Material`, a `Finish` for each of its six faces, and its surfaces |
| A block's `surfaces` | Each a `Face`, the name of an image, a `Tiling`, a tint and a transparency |
| `pointer` | The mouse pointer, if the picture holds one: the name of an image, where its top left is in pixels from the picture's top left, and its size in pixels. Drawn last, flat, unlit |

- A `Transform` is a position and a row-major rotation, the same layout as the core's `CFrame`.
- `Shape` is what is drawn inside the block's box: `Block`, the box itself; `Head`, an upright cylinder whose top and bottom rims are rounded off, as wide, tall and deep as the box; or `Bevelled`, the box with its edges and corners rounded by the block's bevel radius, which is never drawn as more than half its shortest side.
- `Face` is Right, Top, Back, Left, Bottom, Front: the block's +X, +Y, +Z, -X, -Y, -Z, numbered as the `NormalId` enum.
- `Material` is what a block is made of: one for each item of the `Material` enum that a part can have, under the same name, so every item but `Air` and `Water`. `Finish` is what is moulded into a face over the material: `Smooth`, `Studs`, `Inlets`, `Universal` or `Grooves`.
- `Tiling` is `Stretch`, the image once over the whole face, or `Repeat`, one copy for each `studs_per_tile` across and down whatever the size of the face, moved by `offset_studs`.
- An `Image` is rows of RGBA bytes from the top, colour in sRGB, alpha straight. A surface names its image; the host gives the renderer the image under that name with `set_image`. A surface naming an image never given is not drawn.
- Seen from outside the block, an image on a side face has the block's +Y at its top; on the top face it has -Z at its top, on the bottom face +Z. Tiles start at the face's top left corner, seen the same way. `uv_rows` is this mapping.

### Drawing

- Every draw is a mesh that fills the unit cube, once for each instance: the cube, the head or the bevelled block, all in one vertex buffer made in `mesh`. A block is its whole mesh under a white image; a surface is one face of that mesh under its own image, placed by the same arithmetic so it lies at exactly the depth of its block. `plan` turns a frame into the instances and draws without touching the device.
- A corner of a mesh is a place in the unit cube and the way the surface points there. The shader stretches the place to the block's size, then moves it by the instance's bevel radius times that way less twice the place. On the bevelled mesh every corner is a corner of the cube, given once for each way a rounded edge points there, so this draws a true radius in studs on a block of any size; every other mesh is drawn with a radius of zero. A head stretched to its box has its surface tipped to match.
- A face of a head, for an image, is every part of it turned towards that face at all, so an image on the front wraps half way round. A face of a bevelled block is the flat face and the nearer half of each edge round it. Either way the image is laid flat over the box's face, as on a block.
- Order: every solid block, one draw for each shape; the surfaces on solid blocks, one draw for each image, shape and face; then each block with a transparency above 0, farthest first, followed by its own surfaces. Only solid blocks write depth.
- A surface's colour is the image's times the tint, and its alpha the image's times one less the transparency. On a solid block the two colours are mixed as sRGB numbers and then lit as the block is, which is what Studio's ground measures as; on a see-through block the surface is blended over what is behind it. The Baseplate's grid is a white mask tinted black at transparency 0.8.
- Depth is 32-bit float, 1 at the near plane (0.5 studs) and 0 at the far (100,000 studs). It is remade on `resize`.
- The picture is drawn with four samples a pixel and resolved to the target.
- Images get mipmaps, made on the processor, and are sampled repeating with anisotropic filtering.
- `capture` draws a frame off screen and returns its pixels as an `Image`. It waits on the device, which a browser cannot do; there it returns an error.
- The block and sky shaders begin with `diagnostic(off, derivative_uniformity);`, because they take screen-space derivatives inside branches that differ between pixels, which Chrome's WebGPU refuses without it. **Proposed.**

### Light, shadow and sky

Lighting is worked out in linear light and bent to the screen by a tone curve in the fragment shader; there is no bright intermediate picture. `light::Lit` turns a frame's `lighting` into the numbers the shaders use. Its constants and the tone curve are fitted to colours measured from Studio's picture of the Baseplate at 14:30, 06:30 and midnight, for five part colours, lit and shaded, top and side; public documentation gives no formulas. At 14:30 a part's faces and the ground come out within about 5 of 255 levels of Studio's, shadows about 8 too light.

- **One light.** The sun lights the scene while it is above the horizon, the moon otherwise, at about a fifth of the strength. Its strength is `Brightness` times a constant, tinted by one plus `ColorShift_Top`, and fades out as the body nears the horizon.
- **Ambient.** A surface gets the larger of `Ambient` and `OutdoorAmbient`, plus the sky's own light from the way it faces. The sky's light is six colours, one for each axis direction, summed from small copies of the sky images whenever they change and blended by the surface's normal. This is what makes shade blue.
- **Shine.** Plastic gives a soft glint of the light, and a faint reflection of the sky's light that grows at a glancing view. Every other material has its own roughness, which spreads the glint, and its own share of that reflection.
- **Grain.** Plastic has a fine grain, worked out in the shader from numbers hashed in the block's own space, about 26 bumps to a stud with smaller ones on them, so it stays on a part as it moves. It tips the face the light falls on by a little, not the face shadows are looked up from, and fades out where a pixel covers more than a bump. Its size and strength are fitted to Studio's picture of the Baseplate from close by. `SmoothPlastic` is the same without it.
- **Materials.** Every other material has a pattern of its own, made in the shader from the same hashed numbers and from nothing else: no image is read. `material.wgsl` holds them. A pattern is worked out over each face in studs along the block's own axes, measured from the block's centre, so it stays on a part as it moves and is the same size on a part of any size; each face of a block gets different numbers. It gives three things at a point: what the block's colour is multiplied by, how high the face stands, and how much light of the block's own colour the face gives off. The height is taken at three points a little apart, and its slope tips the face the light falls on. The pattern fades to the material's plain colour where a pixel covers more than a few of its finest marks. Each material also has a tint, in `material.rs`, fitted so that a mid grey block comes out the colour Studio shows it; the part's colour multiplies the whole, as in Studio. The shader works out only the pattern of the material it is drawing.
- **Metal.** `Metal`, `Foil` and `DiamondPlate` take almost no light directly. They mirror the sky's light in their own colour, deepened because the sky's light is a blur and a mirror is not, and under the horizon they mirror a grey for the ground. `CorrodedMetal` is a little of this.
- **Neon and ForceField.** Both shine in their own colour and take no light or shadow. A `ForceField` block is drawn with the see-through blocks whatever its `Transparency`, faint seen square on and stronger at a glance.
- **Glass** is smooth and mirrors more of the sky. `CrackedLava` glows in its cracks with the part's colour.
- **Finishes.** `Studs` is a raised square boss with rounded corners, half a stud across, in the middle of every stud of a face; `Inlets` the same as a hollow with a darker floor; `Universal` the two in turn as a chequerboard; `Grooves` lines along both diagonals two studs apart, broken where they cross. They tip the face as a material's relief does and fade with distance. Studs are counted from a corner of the face, so a part whose size is not whole studs has cut ones along two edges, as Studio shows: from the bottom left of a face seen from outside, and on the top face from the corner at +X and +Z.
- **Shadows.** Three shadow maps of 2048 pixels square cover the view out to 28, 120 and 520 studs. Each is fitted round a sphere about its slice of the view and moved in whole texels, so shadows do not crawl as the camera turns or moves. Only solid blocks whose `CastShadow` is true are drawn into them, the faces turned to the sun only. A point is looked up in the nearest map that holds it. Its edge is 3.75 times `ShadowSoftness` studs wide, 0.75 on the Baseplate, wherever the shadow falls, taken with 48 taps over a disc; that is the width Studio's edges measure, near the caster and far from it, so a small part close to a face shades it only faintly. What shades a point shades it fully only from 2.5 studs towards the light and less the nearer it stands, so a part resting on a face hardly shades the face beside it, as in Studio. In the sun's shadow the sky's light on a point is multiplied by 1.13, 1.09 and 1.05 for red, green and blue and the sky it mirrors by 0.5, fitted to Studio's shadows on grey, white and red parts. `GlobalShadows` false turns them off; the moon's shadows are faint. `shadow::cascades` is the fitting and needs no device.
- **Haze.** With an `Atmosphere`, each stud takes a share of the light set by `Density` and gives back the sky's light from the way one looks, tinted by `Color`.
- **Sky.** Drawn first, behind everything: the six face images, the sun and the moon added on top where `CelestialBodiesShown` is true, each spanning its angular size, and stars from a hash, as many as `StarCount`. As the sun sets the images fade to a near-black blue and the stars come out. A face with no image shows `clear`. Seen from inside, the four side images stand upright; the up image's bottom edge meets the top of the front image, and the down image's top edge meets its bottom. `sky::SkyFace` is this mapping.
- `ExposureCompensation` doubles the light for each step, before the tone curve.

### The scene

`placewright-scene` reads the tree into frame data. `blocks(&DataModel)` walks everything under `Workspace` and gives one block for each instance of a class derived from `BasePart`, except `Terrain`, from its `CFrame`, `Size`, `Color`, `Transparency` and `Material`. A part that holds a `SpecialMesh` is drawn as the shape its `MeshType` names: `Head` as a head and `Torso` as a bevelled block, with a radius of 0.08 studs and no more than a fifth of the part's shortest side; the shape is as large as the part times the mesh's `Scale` and moved by its `Offset`. A mesh of any other type changes nothing. `Torso` is the bevelled block by our choice. The public documentation names the items of `MeshType` and describes none of them, and no documented property bevels a part. A `Material` the renderer has no look for is plastic. The six surface types (`TopSurface` and the rest) become the faces' finishes on a `Plastic` part alone, because Studio shows them on no other material: `Studs`, `Inlet` and `Universal` as themselves, `Glue` and `Weld` both as `Grooves`, and the rest smooth. A `LocalTransparencyModifier` on a part or a decal takes its share of what the `Transparency` lets through, so 1 hides it. Each `Decal` child with an image becomes a `Stretch` surface from its `Face`, `TextureContent`, `Color3` and `Transparency`; each `Texture` child a `Repeat` surface, with `StudsPerTileU`, `StudsPerTileV`, `OffsetStudsU` and `OffsetStudsV` as well. The image's name is the content reference as the place states it. `camera(&DataModel)` gives the camera `Workspace.CurrentCamera` names. `lighting(&DataModel)` reads the `Lighting` service and its first `Sky` and `Atmosphere` children; a place with no `Lighting` gets plain daylight. The host calls all three every frame; nothing is kept between frames.

The sun goes round the world's Z axis once a day, as `Lighting:GetSunDirection` measures in Studio: with a = 2π × `ClockTime` / 24 and b = `GeographicLatitude` − 23.5°, the direction towards it is (cos b · sin a, −cos b · cos a, sin b). The moon is at (−x, −y, z) of the sun. `sun_direction` and `moon_direction` are these.

### The default character's images

`placewright_scene::avatar` draws the images the default rig's decals name, in code, each 256 pixels square and clear where it draws nothing, so the part's colour shows through. They reach the renderer from the game's [pack](packs.md) under their content names.

| Content name | On | Shows |
|---|---|---|
| `placewright://avatar/face` | The front of `Head` | Two round eyes with a glint, short brows, an open smile with teeth and a tongue, and a blush on each cheek |
| `placewright://avatar/shirt-front` | The front of `UpperTorso` | A pale band across the chest with a thin line under it, and a round neckline showing skin inside a darker trim |
| `placewright://avatar/shirt-back` | Its back | The band, and a shallow collar |
| `placewright://avatar/shirt-side` | Its two sides | The band |
| `placewright://avatar/sleeve` | The four sides of each upper arm | The band, level with the chest's when the arm hangs, and a darker cuff |
| `placewright://avatar/belt-front` | The front of `LowerTorso` | A leather belt with a brass buckle |
| `placewright://avatar/belt` | Its other three sides | The belt |
| `placewright://avatar/shoe` | The four sides of each foot | A pale sole |

### Placeholder images

The images the Baseplate names are not ours and are never fetched. `placewright_scene::placeholders` draws a stand-in for each in code. The [pack](packs.md) holds each under an id of our own, such as `placewright://textures/grid`, with the reference the place uses as an alias, and the renderer is given it under that reference. An original image replaces a stand-in by taking its place in the pack.

| Content reference | Used by | Stand-in |
|---|---|---|
| `rbxassetid://6372755229` | `Baseplate.Texture` | `grid()`: 512 pixels square, white, the marks in alpha: a fine line each stud about 0.065 studs wide, a heavy line every 4 studs about 0.18 wide, as Studio shows them, their edges a pixel soft, and every other 4-stud square shaded like a chequerboard |
| `rbxasset://textures/SpawnLocation.png` | `SpawnLocation.Decal` | `spawn_mark()`: 256 pixels square, a near-black sunburst (an open ring with eight rays) on a clear background |
| `rbxassetid://6444884337` | The four sides of `Sky` | `sky(face)`: 512 pixels square, coloured by height alone, from deep blue overhead to pale at the horizon and grey below it, with a little grain. Studio shows no clouds in this sky, so there are none |
| `rbxassetid://6412503613` | The up face of `Sky` | The same, for the up face |
| `rbxassetid://6444884785` | The down face of `Sky` | The same, for the down face |
| `rbxassetid://6196665106` | `Sky.SunTextureContent` | `sun()`: 256 pixels square, a white disc with a soft edge on black |
| `rbxassetid://6444320592` | `Sky.MoonTextureContent` | `moon()`: 256 pixels square, a pale blue-grey disc with darker patches on black |

### The player


`placewright-player <place> [--script <file.luau>]... [--server-script <file.luau>]... [--frames N] [--screenshot <file.png>] [--input <file>] [--fly] [--hidden] [--save <folder>] [--animation <id>=<file.rbxm>]... [--pack <pack>]` opens the place in a window. To start, it [wires the roles](#the-players-wiring), logs in, asks the coordinator to join the place, which has the launcher start the game server on a thread of its own and answers with its address and a [ticket](#tickets), and connects a [client](#client-and-server) to that address. The client [joins](#joining-a-server) with the ticket, which fills its empty tree, [starts its scripts](#starting-a-client), and runs the `--script` files. When the window closes, the client [leaves](#leaving) and the run waits for the server to stop.

Each frame it reads the real clock and goes through [one frame of the client](#one-frame-of-both-sides): what the server sent, the scheduler steps that are due with the simulation inside each, the window's input and the render step. Then it reads the blocks from the client's tree and draws, so the camera is placed from the positions the picture shows. It holds, frees, hides and shows the pointer as `UserInputService.MouseBehavior` and `MouseIconEnabled` ask. The pointer is the one `MouseIcon` names if that is one of the scene crate's `cursors`, and its arrow otherwise. A free pointer is the window system's, wearing that image. A held one is hidden and drawn in the picture instead, as the frame's `pointer`: at the middle under `LockCenter`, where it was first held under `LockCurrentPosition`. So it stays exactly still and is never a frame ahead of the camera. The real pointer is put back under it every frame while the window has the keyboard, and the mouse is read as movement of the device. The picture comes from `Workspace.CurrentCamera`, which the [camera script](#the-camera-script) moves. Steps are fixed at 1/60 of a second of simulated time, the same as the headless command; a frame feeds in at most a quarter of a second, so a stall is not caught up.

- `--script` runs a file on the client once its scripts have started.
- `--server-script` runs a file on the game server once the place's own scripts have started, before the player joins.
- `--animation` reads an [animation made in Studio](#animations-from-studio) and has the client play it wherever an animation with that id is loaded, as the command's flag of the same name does.
- A folder named `animations` beside the place file replaces the default animations: `idle`, `walk`, `jump` and `fall`, each an [animation made in Studio](#animations-from-studio) saved as `.rbxm` or `.rbxmx`. One that is absent keeps the bundled clip. The default animation script sets each track's priority itself (idle `Idle`, walk `Movement`, jump and fall `Action`), so a replacement layers as the bundled clip does whatever priority it was saved with. It is for running a place from a file during development; an exported game names its replacements in its project file.
- `--frames` closes the window after N frames, for checks. `--screenshot` writes the last frame to a PNG file and needs `--frames` or an `--input` file that closes the window.
- `--input` delivers [recorded input](#recorded-input).
- `--pack` reads the game's images and default clips from a client [pack](packs.md): a folder, a `.pwpack` file, or an `http://` URL of either. Without it the player makes the engine's own pack in memory. The clips are loaded before the client's scripts start, and the images a picture names are asked for as it is first drawn; at startup the player waits, at most 10 seconds, for those of its first picture. A part whose image has not come is drawn plain.
- `--hidden` keeps the window off the screen. Frames are still drawn and screenshots still taken, so an automated check uses it and disturbs nobody at the machine.
- `--fly` is for development: the default control and camera scripts are left out and the picture is seen through the free camera, until a script sets the camera's `CameraType` to `Scriptable`.
- The command fails if anything was written as an error, on either side.

The **free camera** is the player's `fly_camera` module: W, A, S and D fly along and across the look, Q and E go down and up, Shift is faster, and the mouse turns it while the right button is held. It starts 14 studs above the ground and 28 back from the origin, looking at it: the camera a place saved [stays on the server](#what-a-client-is-told). Scripts neither see it nor move it.

### Recorded input

A file for `--input` is one event a line: the simulated second it is due at, then what happens. The window delivers each at the first frame at or after its time, through `Runtime::push_input`, as it does what a person does; only the translation from the window's own key and button names is passed by.

```text
0.5 key down W
1.5 key up W
1.5 button down Right
1.6 move 200 -40
1.7 button up Right
2.0 wheel 3
2.5 screenshot target/walk.png
3.0 close
```

A key is named as its `KeyCode` item; a button is `Left`, `Right` or `Middle`. `move` is pixels to the right and down, `wheel` is notches away from the user. `screenshot` writes the frame drawn then to a PNG file and `close` ends the run. `#` starts a comment.

### The browser client

`placewright-browser` is the client in a WebAssembly module, built for `wasm32-unknown-unknown` with Luau interpreted, and the page that starts it, in `crates/browser/page`. It runs the same `Client` and `WgpuRenderer` the native player runs. What is the browser's own is chosen in `start`, its startup, and handed in:

| | Native player | Browser client |
|---|---|---|
| Clock | The machine's, from the start of the run | The page's, `performance.now()` |
| Output | `print` to standard output, warnings and errors to standard error | The console: `print` to its log, warnings to its warnings, errors to its errors |
| Surface | The window | The page's canvas, through WebGPU |
| Frames | The window's event loop | The page's `requestAnimationFrame`, which calls `BrowserClient::frame` with its time |
| Connection | What the roles' connector gives | `WebTransportConnector` to the server the coordinator gave; with no coordinator, a loopback whose far end never speaks |
| Coordinator | What the roles' link gives: `HttpsCoordinator` for `--join` | `FetchCoordinator`, the coordinator's API through the page's `fetch` |
| Guest key | Kept in the save folder | Made from `crypto.getRandomValues` (`getrandom` with `wasm_js`) when the page starts, kept in memory only |

Both hosts give each frame to `Client::frame`: what the server sent, the steps `Pace` says are due, what the client tells the server, and the render step. Then each draws the client's tree. The page sizes the canvas to its box in device pixels and hands the client a new size when it changes.

Luau's C runtime is linked as the [spike](spikes.md#three-rules-for-the-client-crate) found. The `c_runtime` module makes Rust allocate through the C runtime and initialises the runtime once, from `start`; `unsafe` is allowed in that module alone. The page's `wasi-shim.js` supplies the eight WASI functions, with no file and no socket, and is given the module's memory before `start` is called.

**Joining.** `start(canvas, pack, coordinator)` joins when given a coordinator: `https://host:port`, or the empty string for the one that served the page. The page passes it from its address: `?join` for the page's own coordinator, `?join=<url>` for another, which needs [CORS](#the-coordinators-api) and so does not work yet. `start` makes a guest key, asks the join through `FetchCoordinator` (the challenge, then the join signed in the module with `placewright-login`, each a `POST` of the wire frame to `/v1/join`), waits for the answer up to 60 seconds, connects to the server's address over WebTransport and sends the ticket, all before the first frame. Once the server has said which player is the client's, `frame` starts the player's own scripts, as the native player does. `leave` drops the client, which closes its connection; the server tells the coordinator. A guest who loads the page again is a new user until browser storage keeps the key.

A joined client takes the images its picture names from a client [pack](packs.md), as the native player does: an `ImageFeed` over a loader through `PageFetch`, asked each frame for what the blocks and the sky name. The pack is `?pack=<url>`, by default `pack`, the folder beside the page, which `run --web-root` serves with the page; the default clips stay the compiled ones. **Proposed:** the `?join` parameter, and the pack beside the page by default.

**A place from a pack, without joining.** With `?pack=<url>` and no `?join`, `start` opens the pack at that URL through `PageFetch`, the page's `fetch` behind the loader's one-function `Fetch` trait. `PackScene`, a development aid, loads the place view, the rig and every image the place names. It sends the place view's frames from the loopback's far end, so they reach the tree through the client's own receive path, builds the rig anchored on the `SpawnLocation`, and sets the camera behind it. Images reach the renderer through the same `ImageFeed`, and each block draws untextured until its image arrives. The page's status then holds `shown`.

With neither, there is no game server: the client's tree holds only its own camera, so the page shows the empty scene, the background colour, and no client script starts. In every case a script compiled in, `GREETING`, prints from Luau and prints again after a `task.wait`, which shows the frames step the scheduler. The page keeps `window.placewright`: whether the client started, the frames drawn, when the module was ready, the client started and the first frame was drawn, `shown`, whether it has joined, how many instances the server has told of, how many images have come and how many are awaited, any error, and `leave()`. Setting its `snapshot` to `"wanted"` makes the next frame replace it with the canvas as a PNG data URL, since a WebGPU canvas can be read only in the task that drew it.

**Building.** `bash scripts/build-web.sh` builds the module with the `web` profile, which is release with `opt-level = "s"`, link-time optimisation, one code unit and symbols stripped; `--dev` builds the debug one. The `wasm-bindgen` tool, at the version `Cargo.lock` holds, makes the module's JavaScript; the script finds one or installs it into `<target>/tools`. There is no `wasm-opt` pass. The page, the shim and the module go to `<target>/web`, to be served over HTTP from a secure origin, which `localhost` and `127.0.0.1` are.

**The browser check.** `bash scripts/check-web.sh` builds, serves `<target>/web` on 127.0.0.1 at a port the system chooses, and opens it in headless Chrome with `--headless=new --enable-unsafe-webgpu --ignore-gpu-blocklist` and a throwaway profile in `<target>/web-check`, which it drives over the DevTools protocol with Node's own WebSocket. It passes only if the client started, drew 120 frames and printed both greeting lines, nothing was written to the console as an error, and the middle of a screenshot is the background colour. The screenshot is `<target>/web-check/browser-check.png`. When the Baseplate is at `places/01-baseplate/Baseplate.rbxl`, or at the path `BASEPLATE` names, a second check writes a client pack of it to `<target>/web-check/pack`, serves it beside the page and opens the page with `?pack=pack`; it passes only if the scene was shown with its images and the middle of `<target>/web-check/browser-pack-check.png` is not the background colour. Shader messages Chrome logs as warnings count as errors in both checks. It needs the WASI SDK, Node 22 or later and Chrome, found in the usual places or named by `CHROME`. It is not part of `scripts/check.sh`, which must pass on a machine with no browser and no graphics card; `check.sh` lints and builds the browser crate for WebAssembly whenever the WASI SDK is there.

On this machine (Chrome 159, Windows 11) the module is 5.3 MB, 1.7 MB with gzip and 1.3 MB with brotli, and the first frame is drawn about 1 to 1.2 s after the page starts loading from 127.0.0.1 with an empty cache: about 0.7 to 1 s until the module is compiled and 0.3 s to start the client.

Not in the page yet: sounds, keeping the guest key, input and the pointer. `Renderer::capture` fails in a browser; the page's `snapshot` reads the canvas instead.

**Proposed:** the crate split (`placewright-simulation` for what both sides step, `placewright-client` for the client, `placewright-browser` for the module); the page holding the frame loop; the `web` profile without `wasm-opt`; the browser check as a script of its own that CI may opt into; and the pack scene as a development aid.

## Physics

`placewright-physics` holds the `PhysicsWorld` trait, `RapierWorld` behind it, and `Physics`, which keeps a world in step with a `DataModel`. No Rapier type crosses the trait: positions and rotations are the core's `CFrame`, vectors are `[f32; 3]`. Lengths are studs, times are seconds, up is +Y.

A body is named by a `BodyId` the caller chooses: `Instance(InstanceId)` for a part, `Free(n)` for a body that belongs to no instance. A character's capsule goes by its root part.

| Method | Behaviour |
|---|---|
| `set_gravity`, `gravity` | The downward acceleration. 196.2 in a new world |
| `set_box(id, BoxDesc)` | Adds a box or replaces the body of that id: `CFrame`, size, fixed or dynamic, whether it collides, and its surface (density, friction, elasticity). A body that stays dynamic keeps its velocity; bodies resting on it are woken |
| `set_capsule(id, CapsuleDesc)` | Adds an upright dynamic capsule that cannot rotate: position, radius, full height, surface. It replaces the body of that id, at rest |
| `remove`, `contains`, `len` | As named |
| `step(dt)` | Advances the simulation |
| `transform`, `set_transform` | A body's `CFrame`. Setting it keeps the velocity |
| `linear_velocity`, `set_linear_velocity` | In studs per second. Setting it wakes the body |
| `set_gravity_scale(id, scale)` | How much of the world's gravity pulls the body: 1 in a new body, 0 for none |
| `is_asleep` | Whether a body has come to rest and is no longer simulated |
| `cast_ray(origin, direction, max_distance, ignore)` | The first body hit: which, how far, where, and the surface normal |
| `cast_ray_where(origin, direction, max_distance, skip)` | The same, passing through every body `skip` says yes to |
| `ground(id, max_distance)` | The body's own shape swept straight down: what it would land on, how far below, and the normal there. A body is grounded when the distance is near zero and the normal points mostly up |

Queries see bodies where they were after the last step, and only bodies that collide. A body that does not collide still has mass and still falls.

### The Rapier world

- `rapier3d` with `enhanced-determinism` and without `parallel` or SIMD: one thread, and the same numbers on every machine and in the browser. The cost is speed: software maths in place of the processor's, and 8-lane SIMD cannot be turned on with it.
- Rapier's tolerances are in metres. A stud is 0.28 m, so the length unit is 1 / 0.28.
- Touching bodies use the mean of their frictions and of their elasticities. A capsule is the exception: the lower of the two is used for both, so a capsule with no elasticity never bounces and one with no friction slides on anything.
- A capsule has continuous collision detection on; boxes do not.
- A size is never less than 0.001 studs, and a body given a position or size that is not a number is not added.

### Keeping it in step with the tree

`Physics::sync(&DataModel)` walks `Workspace`. Every instance whose class derives from `BasePart`, other than `Terrain`, is a box, read from five properties:

| Property | Becomes |
|---|---|
| `CFrame`, `Size` | The box |
| `Anchored` | Fixed if true, dynamic if false |
| `CanCollide` | Whether it collides |
| `CustomPhysicalProperties` | Density, friction and elasticity. Without it the part is Plastic: 0.7, 0.3 and 0.5 |

A part that an enabled `Motor6D` names as its `Part1`, with another part as `Part0`, is no box: it goes where its [joint](#joints) puts it. A part is added when first seen, replaced when any of the five differs from what was last mirrored, and removed when it has left `Workspace` or a joint has taken hold of it. Gravity is `Workspace.Gravity`. The walk compares; it does not listen to signals, so it is the same in deferred and immediate mode.

`Physics::set_claimed(parts)` names the parts something else simulates. They are no boxes and their `CFrame` is not written; the box of a part claimed now is removed at once, so the claimer may use the part's `BodyId` for a body of its own. The [character controller](#the-character) claims every part of a character.

`Physics::step(&mut DataModel, dt)` is one scheduler step of physics:

1. `sync`.
2. Step the world 4 times, each by a quarter of `dt`. At 60 scheduler steps a second that is 240 Hz.
3. Write the transform of each unanchored part that moved to its `CFrame`. A part at rest is asleep and is not written.
4. Destroy each unanchored part whose centre is below `Workspace.FallenPartsDestroyHeight`. A body that is not a part is not looked at; a character's is the business of [health and death](#health-and-death).

It runs once per scheduler step, between `Stepped` and `PostSimulation`. The host hands the script runtime a function with `Runtime::set_simulation`, and the runtime calls it there with the tree and the step's length; the player gives it the physics step. A move made by the simulation is written with `DataModel::set_quietly`, which stores the value and queues no events, so `Changed` does not fire for a part that physics moves.

### Ray casts from scripts

- **`Workspace:Raycast(origin, direction, raycastParams)`** casts a ray from `origin` along `direction`, whose length is how far it reaches. It gives nil for no hit, or a read-only table with `Instance`, `Position`, `Normal`, `Distance` and `Material`.
- **`RaycastParams.new()`** gives a table with `FilterDescendantsInstances`, empty, and `FilterType`, `Exclude`. The ray passes through the listed instances and their descendants, or with `Include` through everything else.
- The script crate knows no physics: the host hands it a function with `Runtime::set_raycast`, and without one a ray hits nothing. The player and the command give it `Physics::cast_ray(origin, direction, skip)`, which casts among the bodies that belong to instances.
- A ray sees what the physics world holds: the boxes that collide, and a character as its capsule, reported as its root part.
- The errors are `Argument 1 missing or nil` and `Unable to cast number to Vector3`.

## The character

`placewright-character` has two modules, kept apart because they end up on different sides of the wire:

- `build` makes a character in the tree. When and where one is made is the server's business.
- `controller` moves every character in the tree. It is the simulation of a player's own character, which runs on that player's client; see [character ownership](project-overview.md#character-ownership). `Characters::move_only(mine)` leaves some characters to another simulation: `mine` is asked each step about each character and says whether this controller moves it. One it does not move gets no body and nothing of it is written, but its parts are still kept from physics, so they stay where the other side's word puts them. `Characters::take_entered()` gives the states each character it moves entered since the last call, in order, for a client to [tell its server](#the-character-across-the-wire).
- `follow` fires, on a copy of a character the other side moves, the signals the controller would: `Follower` on a game server.

### What a character is

A character is a `Humanoid` whose parent, other than `Workspace` itself, holds a part named `HumanoidRootPart`. The controller needs nothing else, so a rig's parts and joints go in the same model without changing it. The root part is found by name, as `Humanoid.RootPart` is in Studio; `Model.PrimaryPart` is not consulted. A second `Humanoid` beside the first moves nothing.

`build_character(&mut DataModel, &CharacterSettings, CFrame)` makes the smallest one under `Workspace`: a `Model` holding a `Part` named `HumanoidRootPart` at the given `CFrame`, 2 by 2 by 1 studs and fully transparent, and a `Humanoid` with `RigType` R15. The root part is the model's `PrimaryPart`. The model is parented last.

`CharacterSettings` holds the model's name, `WalkSpeed`, `JumpHeight`, `JumpPower`, `UseJumpPower`, `MaxSlopeAngle` and `HipHeight`. Its defaults are those of the `StarterPlayer` class and a hip height of 2. `CharacterSettings::from_starter_player(&DataModel)` reads the first five from the place's `StarterPlayer`. The hip height belongs to the rig.

### What scripts and the controller share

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

### The script API of a Humanoid

- **Properties** are those of the class data. `Health`, `MaxHealth` and `BreakJointsOnDeath` are the server's; see [health and death](#health-and-death). `Sit` and `PlatformStand` are held and do nothing.
- **`Move(direction, relativeToCamera)`** keeps the direction to walk in. With `relativeToCamera` the direction is turned, when the call is made, by the turn of `Workspace.CurrentCamera` about the vertical, so that -Z is the way the camera faces along the ground. The errors are Studio's: `Argument 1 missing or nil`, `Unable to cast double to Vector3`, `Unable to cast string to bool`.
- **`GetState()`** gives the state: `None` for a `Humanoid` nothing has simulated, as in Studio.
- **`ChangeState(state)`** takes an item, an item's name or an item's number. Nil, `None` and a name that is no state do nothing. An item of another enum raises `Unable to cast Material to HumanoidStateType`, as in Studio.
- **Signals:** `StateChanged(old, new)`, `Running(speed)`, `Jumping(active)` and `FreeFalling(active)` are fired by the controller, and `Died` and `HealthChanged(health)` by the [server](#health-and-death). `MoveToFinished`, `Seated`, `Climbing`, `Swimming`, `GettingUp`, `FallingDown`, `PlatformStanding`, `Ragdoll` and `Strafing` can be connected and never fire.

### One step

The host calls `Characters::step(&mut DataModel, &mut Physics, dt)` where it would call `Physics::step`, inside the function it gives `Runtime::set_simulation`. In order:

1. `drive`: finds the characters, claims their parts, gives each a body, and turns what its `Humanoid` was asked into the body's velocity. Changes of state and their signals are queued here.
2. `Physics::step`: the world moves.
3. `settle`: each root part's `CFrame` is written from its body, upright and turned the way the character faces, with `set_quietly`.

Driving comes first so that a `Move` or a jump asked for in this step's `Stepped` moves the character in this step. Settling comes last so that the root part and every other part are where the same moment of the world has them. The signals queued in `drive` reach scripts at the step's last resumption point, or right after the simulation in immediate mode.

A root part whose `CFrame` is not the one last written was moved by a script: the body is moved there, keeps its velocity, and takes the turn about the vertical from it. An anchored root part holds the character still.

### The body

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

### Movement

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

### States

A new character is in `None` until its first step.

| From | To | When |
|---|---|---|
| `Running`, `Landed` | `Jumping` | `Jump` is true and a floor holds it. `Jump` is set false in the same step, jump or no jump, so one asked for in the air is dropped |
| Any | `Jumping` | A script called `ChangeState(Jumping)`: it jumps from where it is, the air included |
| `Jumping` | `Freefall` | The next step |
| `Freefall` | `Landed` | A floor holds it |
| `Landed` | `Running` | The next step, if a floor still holds it |
| Any but `Jumping` and `Freefall` | `Freefall` | No floor holds it |
| Any other | `Running` | A floor holds it |
| Any | `Dead` | The state was set to `Dead`, by the [server](#health-and-death) or by `ChangeState`. Nothing leaves it: the controller lets the character go |

`ChangeState` to any other state sets it at once. The next step fires `StateChanged` for it and then moves on from it by the table. A jump with no speed, from a `JumpHeight` or `JumpPower` of zero, does not happen.

A change fires, in order: `Jumping(false)` or `FreeFalling(false)` for the state left, `StateChanged(old, new)`, then `Jumping(true)` or `FreeFalling(true)` for the state entered. `Running(speed)` fires on entering `Running`, and while in it whenever the speed over the ground differs from the last one told by more than 0.1 studs a second or stops being zero or becomes zero. `MoveDirection`, `FloorMaterial` and `Jump` fire their change signals when the controller changes them. `FloorMaterial` is the `Material` of the part that holds the character, and Air when none does.

## The rig and animation

`placewright-rig` holds the rig and clip formats, the joints, and animation playback. It reads text from memory and knows nothing of files or scripts. The script crate puts the playback behind `Animator` and `AnimationTrack`.

### The rig format

A rig is text: one line for each part and each joint. The first line is `placewright-rig 1`; `#` starts a comment.

```text
name DefaultRig
root HumanoidRootPart
hip-height 2
part <Name> size <x y z> at <x y z> color <r g b> [transparency <t>] [shape head | bevel]
joint <Name> <parent part> <child part> at <x y z>
image <Name> <part> <face> <content name>
```

- Positions are studs in the rest pose: upright on Y = 0, centred on the origin, facing -Z. A part's `at` is its centre; a joint's `at` is where it turns. Colours are 0 to 255. No part is turned in the rest pose.
- A joint's `C0` is its pivot seen from the parent part's centre, and its `C1` the pivot seen from the child's. Neither turns anything, so one pivot and the two centres state both exactly.
- `shape head` draws a part as a head and `shape bevel` as a block with bevelled edges; see [the scene](#the-scene). An `image` is a decal on one face of a part: `Right`, `Top`, `Back`, `Left`, `Bottom` or `Front`.
- The joints must make one tree from the root that reaches every part, each joint after the one that holds its parent. A file that does not is refused, with the line of a mistake where there is one.
- It is our own format because a rig of simple shapes needs no mesh format: text is written by hand, shows in a diff, and needs no dependency.

`Rig::parse(&str)` reads one. `Rig::build(&mut DataModel)` makes it in the tree and returns a `Model` with no parent:

- a `Part` of `SmoothPlastic` for each part, named as the file names it, at its rest place, with `CanCollide` false, smooth top and bottom faces and, for all but the root, `Massless` true;
- a `SpecialMesh` named `Mesh` inside each part with a shape, its `MeshType` `Head` or `Torso`;
- a `Decal` for each image, inside its part, with `Face` and `TextureContent`;
- a `Motor6D` for each joint, inside its child part, with `Part0`, `Part1`, `C0` and `C1`;
- a `Humanoid` with the rig's `HipHeight` and `RigType` R15, holding an `Animator`;
- the root part as the model's `PrimaryPart`.

That is a [character](#what-a-character-is) as the controller finds one. Whoever spawns it sets the root part's `CFrame` and the `Humanoid`'s numbers, and gives it a parent.

**Proposed:** the joints are `Motor6D`. New Roblox places build characters with AnimationConstraint joints; `Motor6D` is the long-documented joint with a one-line placement rule, and the rig format names no class, so the choice is the builder's alone.

The default rig is `assets/rigs/default.rig`: the fifteen documented R15 parts and `HumanoidRootPart`, with the joints where a default R15 character has them, 5.456 studs tall, with a `HipHeight` of 2.191. The head is a head, every other part is bevelled, and the face and the clothes are [images](#the-default-characters-images). Its sizes are in the [asset brief](asset-brief.md#the-rig-as-built).

### Joints

A `Motor6D` holds its `Part1` to its `Part0`: `Part1.CFrame = Part0.CFrame * C0 * Transform * C1:Inverse()`. `Transform` is what animation writes; a joint nothing has posed has none.

`placewright_rig::assemble(&mut DataModel)` places every jointed part under `Workspace`, and `assemble_under` does so under any instance:

- A joint counts if it is enabled and both its parts are parts.
- A part that joints hang from and that no joint holds is the root of its assembly. It stays where it is; every part joined to it, directly or through others, is placed from it.
- The moves are written with `set_quietly`, as the simulation's are, so `Changed` does not fire for them.
- A part held by two joints goes where the first to reach it puts it. A ring of joints with no root is left alone.

Only the root of an assembly is simulated: the [physics sync](#keeping-it-in-step-with-the-tree) gives a held part no box, and the character controller claims every part of a character anyway.

### The clip format

A clip is text: keyframes of joint poses. The first line is `placewright-animation 1`.

```text
name walk
length 0.5
looped true
priority Movement
authored-speed 16
at <seconds> [<easing>]
  <Part> [rot <x y z>] [pos <x y z>]
```

- Each `at` starts a keyframe; the lines after it pose joints at that time. A joint is named by the part it moves, its `Part1`, as Roblox matches a joint to an animation.
- `rot` is degrees, turned as `CFrame.Angles(x, y, z)`; `pos` is studs. Together they are the joint's `Transform`.
- A keyframe's easing shapes the way from it to the joint's next keyframe; it is linear if not given. It is `linear`, `constant`, or `cubic`, `elastic` or `bounce` with `-in`, `-out` or `-in-out`, named as `TweenService` names its curves. `constant` holds, then jumps.
- A joint a keyframe leaves out is not keyed there. Before its first keyframe and after its last, a joint holds that pose. A joint the clip never names is not moved by it.
- `priority` is an item of `AnimationPriority`. `authored-speed` is the speed in studs per second at which the clip's feet do not slide.
- Between two keyframes the move is a straight line and the turn the shortest one, at a steady rate before easing.

`Clip::parse(&str)` reads one; `Clip::sample(part, time)` gives a joint's pose. A clip also holds markers, each a time, a name and, for a marker that is not a named keyframe, a value. Only [animations from Studio](#animations-from-studio) have them: the text has no way to write one.

### Bundled content

The default rig and four clips are compiled into the rig crate from `assets/`, and `placewright_rig::bundled` gives them parsed. Each has a content name of our own:

| Content name | File | Length | Loops | Priority |
|---|---|---|---|---|
| `placewright://rigs/default` | `assets/rigs/default.rig` | | | |
| `placewright://animations/idle` | `assets/animations/idle.anim` | 3 | Yes | Idle |
| `placewright://animations/walk` | `assets/animations/walk.anim` | 0.5 | Yes | Movement |
| `placewright://animations/jump` | `assets/animations/jump.anim` | 0.3 | No | Action |
| `placewright://animations/fall` | `assets/animations/fall.anim` | 0.6 | Yes | Action |

An `Animation` whose `AnimationId` is one of the four names loads that clip. `Runtime::add_animation(name, Clip)` makes another clip loadable under another name. An asset id is matched however Roblox's documentation writes it: `rbxassetid://123` and `http://www.roblox.com/asset/?id=123`, with `https` or without `www.`, are one name. The [pack](packs.md) holds the rig and the four clips under these names; a client loads the clips from it before its scripts start and adds each with `add_animation`, so the compiled ones play only if the pack's cannot be had. Nothing reads the rig's content name yet.

### Animations from Studio

A developer's animations are made in Studio's Animation Editor for an R15 character and saved as a `KeyframeSequence`. `placewright_place::read_animation(bytes)` reads a model file holding one, binary or XML, into a `Clip`; `read_animation_with_report` also lists what it left out. It takes bytes, not paths.

- The first `KeyframeSequence` in the file is the animation. Its `Name`, `Loop` and `Priority` become the clip's; its length is the time of its last `Keyframe`, as the [`KeyframeSequence` reference](https://create.roblox.com/docs/reference/engine/classes/KeyframeSequence) states. Keyframes are sorted by `Time`.
- Every `Pose` under a keyframe, however deep, keys the joint whose `Part1` has the pose's name, at the keyframe's time, with its `CFrame` as the joint's `Transform` ([`Pose`](https://create.roblox.com/docs/reference/engine/classes/Pose)). The nesting follows the rig's joints and adds nothing. A pose with a `Weight` of 0 keys nothing: Studio saves one for the root part and for a joint that is not keyed at that time, to hold the poses under it. A joint posed twice in one keyframe keeps the first.
- A pose's `EasingStyle` and `EasingDirection` shape the way to the joint's next key. `PoseEasingDirection` names `In` and `Out` the other way round from `TweenService` ([`PoseEasingDirection`](https://create.roblox.com/docs/reference/engine/enums/PoseEasingDirection)), so a pose's `Out` is a clip's `-in` curve. `Cubic` and `CubicV2` are both cubic. `Constant` holds whatever the direction.
- A keyframe not named `Keyframe` becomes a marker with its name, and a `KeyframeMarker` a marker with its name and `Value`.
- Left out: `NumberPose`s, which drive the face's controls, and the `Folder`s that hold them; `AnimationRigData`; and any other class. Poses that name no part of the rig, such as the bones and attachments of a skinned body, are kept in the clip and move nothing.
- A file with no `KeyframeSequence` but a `CurveAnimation` is refused as not supported yet.

The default R15 animations of Roblox's avatar play on the default rig: the 15 joints are matched by name and the bodies agree on a `HipHeight` of 2. A test reads each from `places/animations/roblox-default/` when it is there, plays it for its length, and checks that every joint stays attached, no value is lost, looped ones loop and the others stop. The files are kept for that test only; [the decision log](../history/decisions.md) has the rule.

The reader lives in `placewright-place`, which is not client-safe, so the browser client cannot read a model file. The packager is to turn each animation into our [clip format](#the-clip-format) when it packs a game, and ship that text under the asset's id; the client reads only text. That needs a writer for the clip format, and markers in it, which do not exist yet.

### Playback

`placewright_rig::Animator` plays clips for one rig. It touches neither the tree nor a clock: the caller advances it and takes the pose.

- `load(clip)` makes a track. A track has a time, a speed, a weight, the weight it is fading towards, and its own `looped` and `priority`, which start as the clip's.
- `play(track, fade, weight, speed)` fades the weight to `weight` over `fade` seconds. A track that was not playing starts from the beginning.
- `stop(track, fade)` fades the weight to zero. The track is no longer playing at once, and goes on moving joints until its weight is zero.
- `advance(dt)` moves every track on and reports `DidLoop`, `Stopped`, `Ended`, and `Reached` for each marker a playing track passes, after the time it was at and up to the time it reaches. A looped track wraps round. A track that does not loop holds its last pose and stops itself with a fade of 0.1 seconds, which starts at the next call.
- `pose()` gives each joint its mixed pose. For one joint, the tracks of the highest priority that move it are mixed by their weights. If those weights add up to less than one, what is left goes to the next priority down in the same way, and what is left at the bottom to the rest pose. Weights that add up to more than one are shares of the whole.
- Priorities run `Core`, `Idle`, `Movement`, `Action`, `Action2`, `Action3`, `Action4`, lowest first.

### The script API of animation

- **`Animator:LoadAnimation(animation)`** gives a new `AnimationTrack`, an instance with no parent. An `AnimationId` that names no clip warns `Animation "x" is not known; its track is empty` and gives a track of length 0. Nil raises `Argument 1 missing or nil`; an instance that is not an `Animation` raises `Unable to cast Instance to Animation`.
- **`Animator:GetPlayingAnimationTracks()`** lists the tracks that are playing.
- **`AnimationTrack:Play(fadeTime, weight, speed)`**, **`:Stop(fadeTime)`**, **`:AdjustSpeed(speed)`** and **`:AdjustWeight(weight, fadeTime)`**. A fade is 0.1 seconds, and a weight and a speed 1, if not given.
- **Properties:** `Animation`, `Length`, `IsPlaying`, `Speed`, `WeightCurrent` and `WeightTarget` are read; `TimePosition`, `Looped` and `Priority` can be set. What a script sets takes effect at the next step, or at the track's next method call.
- **Signals:** `Stopped` when a track stops playing, `Ended` when it has also faded out, `DidLoop` each time a looped track wraps round, `KeyframeReached(name)` when it passes a named keyframe.
- An `Animator` poses the joints under the instance its parent is in: the model that holds its `Humanoid` or `AnimationController`. Once it has loaded a track, a joint no track moves is put back to rest every step.
- **`PlaceWrightDev.DefaultRig()`** is temporary and for development: it gives a new default rig with no parent, so a script can show one that is no player's character.

### One step of animation

The runtime does this inside [a scheduler step](#the-task-scheduler); a host calls nothing for it.

1. Before `PreSimulation`: every `Animator` that has loaded a track takes what scripts set on its tracks, advances by the step's length, writes each track's state to its instance and each joint's pose to its `Transform`, and fires the tracks' signals.
2. `PreSimulation` and `Stepped` fire.
3. The host's simulation runs: the character controller and physics move the root parts.
4. `assemble` places every jointed part from its root.
5. `PostSimulation` and `Heartbeat` fire.

Animation comes before the simulation as on Roblox, whose documentation has a script write `Transform` in `Stepped` to pose a joint over an animation. That works here in immediate mode. A script that waits on `Heartbeat` sees the parts where this step put them; one that waits with `task.wait` is resumed before the step's animation.

## Players, spawning and respawning

`placewright-players` is the server's side of a player: it makes and destroys instances and decides where a character stands. It knows nothing of input, the camera, drawing or how a character moves, which are the client's; see [character ownership](project-overview.md#character-ownership). Its time is the seconds it is stepped with, and its random numbers come from the host.

The script runtime holds one `Server` and steps it. A game server calls `Runtime::add_player(&User)` for each client that joins, with the user the client named. The headless command has one tree and no client, so it calls `Runtime::add_local_player(&User)` instead, after `start_scripts`, with `User::default()`: the name and display name `Player` and the `UserId` 1. A client's runtime is told `Runtime::follow_server()` at startup: its tree is a copy, so it adds no player and loads no character, and [only watches health](#health-and-death). `Runtime::set_spawn_random` gives the server the host's random numbers; without them its choices follow a fixed sequence, so a run is repeatable.

### Joining

`add_player` and `add_local_player` do, in order:

1. Make a `Player` under `Players` with `Name`, `DisplayName`, `UserId` and `Neutral` true, holding an empty `PlayerGui`, `PlayerScripts` and `Backpack`.
2. `add_local_player` alone sets `Players.LocalPlayer`; a game server has none. `PlayerAdded(player)` fires.
3. A resumption point, so a listener of `PlayerAdded` can connect to `CharacterAdded` in time.
4. If `Players.CharacterAutoLoads` is true, loads the character as below.
5. A resumption point.

`Runtime::remove_player` fires `PlayerRemoving` and destroys the character and the `Player`; a game server calls it when a client's connection closes.

The server copies nothing into the containers. The scripts of `StarterPlayerScripts` and `StarterCharacterScripts` reach the player through [the starter containers](#the-starter-containers), which listen to the player; `fill_player` and `fill_character` in the server are where `StarterGui` and `StarterPack` will be.

### Loading a character

`Server::load_character`, which is `Player:LoadCharacter()`, the first spawn and every respawn:

1. `CharacterRemoving(old)` fires and the old character is destroyed, if there is one.
2. The `Backpack` and the `PlayerGui` are emptied.
3. A spawn point is chosen.
4. The character is built: a copy of the `Model` named `StarterCharacter` under `StarterPlayer` if there is one, else the default rig. The rig's `Humanoid` is a copy of the `Humanoid` named `StarterHumanoid` under `StarterPlayer` if there is one, keeping the rig's `HipHeight`, `RigType` and `Animator`; otherwise it takes `WalkSpeed`, `JumpHeight`, `JumpPower`, `UseJumpPower` and `MaxSlopeAngle` from `StarterPlayer`'s `Character` properties.
5. The model is named after the player, its `Humanoid.DisplayName` is the player's, and its `Health` is its `MaxHealth`.
6. The root part is put upright over the spawn point, `HipHeight` and half its own height above it, which is where it stands, and turned the way the spawn faces along the ground. The jointed parts are placed from it.
7. If the spawn's `Duration` is above zero, the character gets a `ForceField`, destroyed that many seconds later. It is data only: nothing draws it.
8. The character is parented to `Workspace`, `Player.Character` is set, and `CharacterAdded(character)` and then `CharacterAppearanceLoaded(character)` fire.

The call does not yield: the character is there when it returns.

### The spawn point

- `Player.RespawnLocation` is used if it is a `SpawnLocation` under `Workspace` that is open to the player.
- Otherwise the candidates are every `SpawnLocation` under `Workspace` whose `Enabled` is true and that is open to the player, and the host's random number picks one.
- A spawn is open to a player if its `Neutral` is true, or if the player's `Neutral` is false and the two `TeamColor`s are equal.
- The point is the middle of the spawn's top: its position raised by half its extent along the vertical, however it is turned.
- With no candidate the point is the origin, facing -Z.
- If the root part of a character already stands within `SPAWN_CLEARANCE` (3 studs) of the point, across the ground, the point moves to the first that is clear on rings round it, 3 studs apart, starting at the pad's right and going round, as long as it stays on the pad. With none clear it stays in the middle. **Proposed:** Roblox does not document where a second character goes on a spawn that is taken; ours must not be put inside another, which the physics would push apart.

On the Baseplate the root part's centre is at (0, 4, 0): the pad's top is at 1, the hip height is 2 and the root part is 2 tall.

### Health and death

The server's `health` module looks at every `Humanoid` under `Workspace` once a step. It compares; it does not listen to signals.

- `Health` is held between 0 and `MaxHealth`. A change since the last step fires `HealthChanged(health)`.
- A `Humanoid` dies when its `Health` is 0, when a script put it in the `Dead` state, or when its character had a root part and has none.
- Dying sets `Health` to 0 and the state to `Dead`, stops the walk and fires `Died`. From then on `Health` is put back to 0 and the state to `Dead` every step.
- With `BreakJointsOnDeath` true, every joint under the character is destroyed and every part but the root collides and is tipped 20 degrees, each another way, so that the rig does not stay standing as a stack of boxes. The parts are then the world's own: they fall and lie on the floor.
- A character whose root part is unanchored and below `Workspace.FallenPartsDestroyHeight` has every part destroyed, all in the same step, which kills its `Humanoid`. The physics step never sees a character's parts, so the two do not meet.
- `Humanoid:TakeDamage(amount)` takes the amount from `Health`, within the same range, unless a `ForceField` is beside the `Humanoid` or in its root part, or the `Humanoid` is dead. A negative amount heals.

A runtime that [follows a server](#which-side-does-what) does all of this to its own copy but the fall and the breaking of joints: a character below the height keeps its parts there until the server, which is told where it is, takes them away, and a dead character's joints go, and its parts lie, where the server's changes say. So `HealthChanged` and `Died` fire on a client too, and its copy of a character that died comes apart as the server's does.

The [controller](#the-character) lets go of a character whose state is `Dead`: `StateChanged` fires for it, `MoveDirection` is zero, its capsule leaves the world and only its root part is kept from physics, where it died.

### Respawning

When the `Humanoid` of a player's character has died and `Players.CharacterAutoLoads` is true, the player is given `Players.RespawnTime` seconds, read at that moment. The step in which that time is up loads a new character. At 60 steps a second and the Baseplate's 3 seconds that is 180 steps after the step of the death. With `CharacterAutoLoads` false nothing respawns; a script calls `LoadCharacter`. A character a script destroys is not replaced.

### The script API of players

- **`Players`:** `LocalPlayer`, `RespawnTime` and `CharacterAutoLoads` are properties from the class data. `GetPlayers()` lists the `Player` children in the order they joined. `GetPlayerFromCharacter(model)` gives the player whose `Character` is that instance, or nil. Signals: `PlayerAdded(player)`, `PlayerRemoving(player)`.
- **`Player`:** `Name`, `DisplayName`, `UserId`, `Character`, `RespawnLocation`, `Neutral` and `TeamColor` are properties. `LoadCharacter()` and `LoadCharacterAsync()` are the same call. On a client they raise `LoadCharacter failed: a character can only be loaded by the game server`. Signals: `CharacterAdded(character)`, `CharacterRemoving(character)`, `CharacterAppearanceLoaded(character)`.
- In deferred mode a listener of `CharacterRemoving` runs once the new character is in place, and one of `CharacterAdded` at the next resumption point, when the character is already in `Workspace`.

### One step of the server

The runtime runs `Server::step` inside [a scheduler step](#the-task-scheduler), after the host's simulation and the placing of jointed parts and before `PostSimulation`:

1. A `ForceField` whose time is up is destroyed.
2. Health and death, as above.
3. A player whose character died starts its respawn time.
4. A player whose respawn time is up gets a new character.

## Input and the camera

The host tells the runtime what the keyboard, the mouse and the window did, and reads back what it must act on. Nothing here names a window type: a native window and a browser canvas use the same calls.

### The host's side

`placewright_core::input` holds plain values:

| Type | Is |
|---|---|
| `Key` | A key, named after its `KeyCode` item (`Key::W`, `Key::LeftShift`). `Key::name()` gives that name; the number comes from the class data |
| `MouseButton` | `Left`, `Right`, `Middle`: `UserInputType.MouseButton1`, `2` and `3` |
| `InputEvent` | `KeyDown(Key)`, `KeyUp(Key)`, `MouseButtonDown(MouseButton)`, `MouseButtonUp(MouseButton)`, `MouseMove { position, delta }`, `MouseWheel(f32)`, `FocusLost`, `FocusGained` |
| `MouseBehavior` | `Default`, `LockCenter`, `LockCurrentPosition` |

Positions are pixels from the top left of the viewport, Y downwards. The wheel is positive away from the user, one per notch.

On the script crate's `Runtime`:

| Method | Does |
|---|---|
| `push_input(InputEvent)` | Queues an event. It may be called at any time |
| `render_step(dt)` | Runs the part of a frame that comes before it is drawn; see below |
| `set_viewport_size([f32; 2])` | Sets the current camera's `ViewportSize`. If `Workspace.CurrentCamera` is nil, the workspace's first `Camera` becomes current, or one is made |
| `mouse_behavior()` | `UserInputService.MouseBehavior`, for the host to lock or free the pointer |
| `mouse_icon_enabled()` | `UserInputService.MouseIconEnabled`, for the host to show or hide the pointer |
| `camera()` | `Workspace.CurrentCamera` as a `CameraView`: the instance, its `CFrame` and its `FieldOfView`. None if there is no current camera |

While the mouse is locked the host reports the movement the user tried to make as `delta` and leaves `position` where the pointer is held.

### One frame

`render_step(dt)` takes the seconds since the previous frame. It does not advance time and resumes no waiting task; `step` does that. In order:

1. Each queued event is delivered in the order pushed: what is held and where the mouse is are updated, the event's `InputObject` is updated, the signal of `UserInputService` fires, and a resumption point follows. So a listener sees the state as of its own event, even when a key goes down and comes up in one frame.
2. The functions bound with `BindToRenderStep` are called with `dt`, lowest priority number first and, among equals, in the order bound. Each runs in its own thread; an error in one is reported and the rest still run.
3. `PreRender(dt)`, then `RenderStepped(dt)`, fire on `RunService`.
4. A resumption point.

The host calls it once a frame, then runs the scheduler steps that are due, then draws with the camera as it is. A host that never calls it, such as the headless command, never fires these signals.

### What an event becomes

| Event | Signal | `UserInputType` | `UserInputState` | `Position` | `Delta` |
|---|---|---|---|---|---|
| `KeyDown`, `KeyUp` | `InputBegan`, `InputEnded` | `Keyboard` | `Begin`, `End` | 0, 0, 0 | 0, 0, 0 |
| `MouseButtonDown`, `MouseButtonUp` | `InputBegan`, `InputEnded` | `MouseButton1`, `2` or `3` | `Begin`, `End` | The pointer, Z 0 | 0, 0, 0 |
| `MouseMove` | `InputChanged` | `MouseMovement` | `Change` | The pointer, Z 0 | The movement, Z 0 |
| `MouseWheel` | `InputChanged` | `MouseWheel` | `Change` | The pointer, Z the turn | 0, 0, 0 |

- Each signal passes the `InputObject` and `gameProcessedEvent`, which is always false: nothing of the engine takes input yet.
- An `InputObject` is an instance with no parent. `KeyCode` is the key for the keyboard and `Unknown` otherwise. There is one object for each key, each mouse button, the mouse's movement and the wheel; it is updated for each event, so its change signals fire.
- A `KeyDown` for a key already held is ignored, which drops the repeats a held key sends. A `KeyUp` or `MouseButtonUp` for something not held is ignored.
- `KeyDown(Space)` also fires `JumpRequest`, once.
- `FocusLost` releases every key and then every button held, each with its `InputEnded`, in the order they went down, and then fires `WindowFocusReleased`. `FocusGained` fires `WindowFocused`.

### The script API

- **`UserInputService`:** the signals above; `IsKeyDown(keyCode)`, `IsMouseButtonPressed(userInputType)`, `GetKeysPressed()`, `GetMouseButtonsPressed()`, `GetMouseLocation()`, `GetMouseDelta()`; and the properties `MouseBehavior` and `MouseIconEnabled`. `IsKeyDown` and `IsMouseButtonPressed` give false for anything that is not an item of their enum, and raise `Argument 1 missing or nil` for nil, as Studio does.
- `GetMouseDelta()` is the sum of the movement delivered in the current frame, and zero while `MouseBehavior` is `Default`.
- **`RunService`:** `PreRender`, `RenderStepped`, `BindToRenderStep(name, priority, function)` and `UnbindFromRenderStep(name)`. Binding a name again replaces the function. Unbinding a name that is not bound does nothing. A priority that is not a number raises `Unable to cast RenderPriority to int`, as Studio does.
- **`Camera`:** `Workspace.CurrentCamera` and the properties `CFrame`, `Focus`, `FieldOfView`, `CameraType`, `CameraSubject` and `ViewportSize` are plain properties from the class data. `ViewportSize` is read-only to scripts. Nothing in the runtime moves the camera: a script does.
- These methods and signals are members of their own service only. On any other instance the name is "not a valid member".

### Value arithmetic

Rotation maths is done in 64-bit and stored as 32-bit floats. The numbers match what Studio printed for the same expressions to 5 decimal places.

| Type | Has |
|---|---|
| `CFrame` constructors | `new()`, `new(position)`, `new(position, lookAt)`, `new(x, y, z)`, `new(x, y, z, qX, qY, qZ, qW)`, `new` with 12 numbers, `lookAt(at, lookAt, up?)`, `lookAlong(at, direction, up?)`, `Angles` and `fromEulerAnglesXYZ`, `fromOrientation` and `fromEulerAnglesYXZ`, `fromAxisAngle`, `fromMatrix`, and `CFrame.identity` |
| `CFrame` fields | `Position`, `Rotation`, `X`, `Y`, `Z`, `LookVector`, `RightVector`, `UpVector`, `XVector`, `YVector`, `ZVector` |
| `CFrame` methods | `Inverse`, `Lerp`, `ToWorldSpace`, `ToObjectSpace`, `PointToWorldSpace`, `PointToObjectSpace`, `VectorToWorldSpace`, `VectorToObjectSpace`, `GetComponents`, `components`, `ToEulerAnglesXYZ`, `ToEulerAnglesYXZ`, `ToOrientation`, `FuzzyEq` |
| `CFrame` operators | `*` with a `CFrame` or a `Vector3`, `+` and `-` with a `Vector3` |
| `Vector3` | `X`, `Y`, `Z`, `Magnitude`, `Unit`; `Dot`, `Cross`, `Lerp`, `FuzzyEq`, `Angle`, `Max`, `Min`; `+`, `-`, `*`, `/`, `//`, unary minus; `zero`, `one`, `xAxis`, `yAxis`, `zAxis` |
| `Vector2` | `X`, `Y`, `Magnitude`, `Unit`; `Dot`, `Cross`, `Lerp`; the same operators; `zero`, `one`, `xAxis`, `yAxis` |

- A frame looking at a point straight above or below it takes the X axis as up, as Studio does. Looking at its own position gives a rotation that is not a number, as in Studio.
- `Lerp` moves the position in a straight line and the rotation at a steady rate along the shortest turn; a fraction outside 0 to 1 carries on past either end.

## Client scripts and the defaults

A client script is a `LocalScript`, or a `Script` whose `RunContext` is Client. It runs only in a runtime that has a local player, and only the host gives it one, at startup, with `Runtime::start_client_scripts(player)`. Nothing else asks which side a runtime is on: one that is never given a local player never starts a client script. The player gives its runtime one; the headless command does not.

### Where client scripts run

An enabled client script runs when it is under the local player's `PlayerScripts`, `PlayerGui` or `Backpack`, under `Player.Character`, or under `ReplicatedFirst`, however deep.

- `start_client_scripts` starts the ones already there: those in `ReplicatedFirst`, then the player's, then the character's. A resumption point follows.
- From then on one starts when it arrives. The runtime listens to `DescendantAdded` on the root, and to the player's `CharacterAdded` and the change of its `Character`, which finds the scripts of a character that was in the tree before the player named it. So a script starts at the resumption point that delivers its arrival, or at once in immediate mode.
- Each starts once, in its own thread, with `script` set and its full name as chunk name, as a server script does.
- Server scripts start as before, with `start_scripts`. A `LocalScript` anywhere else, such as `Workspace` or `StarterPlayerScripts` itself, does not run.

### The starter containers

`placewright_starter::starter::attach(&Rc<RefCell<DataModel>>, player)` gives a player what the starter containers hold, now and for as long as it lasts:

1. The player takes these properties of `StarterPlayer`: `CameraMaxZoomDistance`, `CameraMinZoomDistance`, `CameraMode`, `DevCameraOcclusionMode`, `DevComputerMovementMode`, `DevComputerCameraMovementMode` as `DevComputerCameraMode`, and `EnableMouseLockOption` as `DevEnableMouseLock`.
2. Each child of `StarterPlayerScripts` is copied into the player's `PlayerScripts`.
3. Each child of `StarterCharacterScripts` is copied into the player's character, if it has one, and into every later one: `attach` listens to the player's `CharacterAdded` and to the change of its `Character`.

A copy is the whole subtree, and a reference inside it to an instance inside it points at the copy. A child is left out if the target already holds one of its name and class, so copying twice adds nothing. `copy_player_settings`, `copy_player_scripts` and `copy_character_scripts` do each part alone, as plain functions of the tree.

Whoever decides the tree calls `attach`: a game server, for each player that joins. A client holds a copy of the server's tree, and what `attach` made there arrives with the rest. It calls `attach_defaults(model, player)` instead, which does steps 2 and 3 for the [default scripts](#the-default-scripts) alone, the one thing a server does not send.

**Proposed:** the server fills each player's `PlayerScripts` and tells it to that player alone, so that one rule covers every starter container. Roblox's reference pages label `PlayerScripts` "Not Replicated", which suggests that there the client fills it.

### The default scripts

Three `LocalScript`s, original Luau written against the script API above, in `assets/scripts/` and compiled into the starter crate, which a game server and a client both link. `placewright_starter::defaults::install(&mut DataModel, Wanted)` puts them into the place before any player's scripts are copied, and makes `StarterPlayer` and its two containers if the place lacks them:

| Script | File | Goes into | Left out when |
|---|---|---|---|
| `DefaultControl` | `control.luau` | `StarterPlayerScripts` | It holds a child named `PlayerModule` or `DefaultControl`, or `StarterPlayer.CreateDefaultPlayerModule` is false |
| `DefaultCamera` | `camera.luau` | `StarterPlayerScripts` | The same, with `DefaultCamera` |
| `DefaultAnimate` | `animate.luau` | `StarterCharacterScripts` | It holds a child named `Animate` or `DefaultAnimate` |

So a place's own `PlayerModule` or `Animate` replaces the default, as on Roblox; a place that names a script as ours replaces that one alone. `Wanted` lets the host leave any of the three out.

**Both sides carry a copy, and none crosses.** A game server installs all three when it starts, so its tree shows them where Studio does, and [`attach`](#the-starter-containers) copies them into each player's `PlayerScripts` and characters with the place's own. It never runs them: a server's runtime has no local player. A client installs its own from its own build. `defaults::is_default(model, id)` says an instance is one of them, in a starter container or a copy: a `LocalScript` with a default's name and exactly its source. The server's replicator [skips](#what-a-client-is-told) those, so the source of a default script is never sent; a place's own script, whatever its name, is told like any instance. Both sides read the same replicated starter containers, so both leave out the same defaults.

### Starting a client

The `Client` does this once the server has said which `Player` is its own, in `Client::start_scripts`, the one place that decides its runtime has a local player:

1. `defaults::install` on its copy of the tree, with all three scripts, or the animation script alone under `--fly`.
2. `starter::attach_defaults`.
3. `Runtime::start_client_scripts`.

### The control script

Bound to the render step at priority 100. Each frame it calls `Humanoid:Move(direction, true)` on the local player's character, so the walk is relative to the camera, and sets `Humanoid.Jump` while Space is down, so a held Space jumps again on landing.

| Key | Does |
|---|---|
| W, Up | Forward |
| S, Down | Back |
| A, D | Left, right |
| Space | Jump |

Opposite keys cancel. It does nothing while `Player.DevComputerMovementMode` is `Scriptable` or the `Humanoid`'s `Health` is zero.

### The camera script

Bound to the render step at priority 200. When it starts it sets the current camera's `CameraType` to `Custom`; from then on it moves the camera only while the type is `Custom`, and leaves the camera, the mouse and the character alone otherwise. For each new character it sets `CameraSubject` to the `Humanoid`.

- **What it follows.** For a `Humanoid`, the point 1.5 studs above the middle of its character's root part, moved by `Humanoid.CameraOffset`; for a part, its position. The followed point closes on that at a rate, and jumps to it when it is more than 20 studs off. `Camera.Focus` is the followed point.
- **Where it is.** Behind the followed point by the zoom distance, along the way it looks: `CFrame.new(point) * CFrame.Angles(0, yaw, 0) * CFrame.Angles(pitch, 0, 0) * CFrame.new(0, 0, distance)`. The first character is looked at from behind; a later one keeps the direction.
- **Turning.** The mouse turns it while the right button is down, and the left and right arrows turn it. While the button is down `MouseBehavior` is `LockCurrentPosition`.
- **Zoom.** The wheel, or I and O, change the wanted distance, between `Player.CameraMinZoomDistance` and `CameraMaxZoomDistance`; the distance closes on it at a rate. `CameraMode` `LockFirstPerson` holds it at the nearest.
- **First person.** A wanted distance under 1 stud goes to the nearest allowed. Then `MouseBehavior` is `LockCenter`, the mouse turns the view with no button, and the character is turned the way the camera faces: the script sets `Humanoid.AutoRotate` false and writes the root part's `CFrame`.
- **Mouse lock.** Either Shift key switches it, unless `Player.DevEnableMouseLock` is false. It holds the mouse and turns the character as first person does, from 1.75 studs to the right of the followed point. While it is on, `UserInputService.MouseIcon` is `placewright://cursors/mouse-lock`, a white ring and dot edged in dark that `placewright-scene` draws in `cursors`; first person alone keeps the arrow.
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

### The animation script

One copy runs in each character. It loads the four [bundled clips](#bundled-content) through the `Humanoid`'s `Animator`, each from an `Animation` named after it, and plays them from `Humanoid.StateChanged` and `Humanoid.Running`:

| Clip | Plays |
|---|---|
| idle | Always, under the others |
| walk | While on the ground and faster than 0.5 studs a second, at the speed divided by 16; fades over 0.15 seconds |
| jump | From entering `Jumping`, fading in over 0.1 seconds; it ends by itself |
| fall | From entering `Freefall`, fading in over 0.3 seconds under the jump |

Any other state is the ground: jump and fall stop over 0.1 seconds. `Humanoid.Died` stops all four over 0.2 seconds and nothing plays again.

## The transport

`placewright-transport` carries messages between a client and a game server. It knows nothing of the core.

### The interface

Every call returns at once: a send queues bytes, and the frame loop drains what has arrived. Nothing assumes threads, files, sockets or an async runtime, so QUIC (`quinn`), WebTransport (`wtransport`) and the browser's own WebTransport can sit behind it.

| Trait | Methods |
|---|---|
| `Connection` | `send(channel, &[u8])`, `recv(channel) -> Option<Vec<u8>>`, `state()`, `close(code, reason)`, `max_datagram_size()`, `remote_address()`, `is_closed()` |
| `Listener` | `address()`, `accept() -> Option<Box<dyn Connection>>` |
| `Connector` | `connect(address) -> Result<Box<dyn Connection>, ConnectError>` |
| `MessageConnection` | `send_message(channel, &M)`, `recv_message::<M>(channel) -> Option<Result<M, FrameError>>`; implemented for every `Connection` |

- **Channels:** `Reliable` delivers every message once and in order (a stream). `Unreliable` may lose or reorder and takes at most `max_datagram_size()` bytes (datagrams).
- **State:** `Connecting`, `Open`, or `Closed` with which side closed, a code (0 is normal) and a reason, as QUIC and WebTransport both carry. Once closed, sends fail; messages that arrived before the close can still be received. Dropping a connection closes it.
- **Addresses** are strings the transport parses. A game server's is the `QuicAddress` in `placewright_transport::address`, which native clients and browsers both read; see [certificates and addresses](#certificates-and-addresses).
- **Errors:** a connect fails at once only for an address that does not parse (`InvalidAddress`) or, on the loopback, a name nobody listens at (`Refused`); a network transport finds out later and closes the connection. A listen fails with `InvalidAddress`, `AddressInUse` or `Failed` with why.
- **Close codes of the transport's own**, in `placewright_transport::close`, sit at the top of the `u32` range so they never meet an application's codes, which count up from 1: `UNREACHABLE` (nothing answered the connect in time, or it was refused), `HANDSHAKE_FAILED` (a certificate that does not match, or another protocol), `TIMED_OUT` (the other end stopped answering) and `PROTOCOL` (the other end broke the transport's rules). A close the transport makes itself counts as this end's (`Side::Local`), except one the other end's transport made.
- The traits do not require `Send`, because the browser's objects cannot cross threads; the loopback is `Send`.

### The frame

Every message crosses as one frame. A connection carries one message type, usually an enum, whose `Message` impl gives each variant a kind byte and writes and reads its payload through `Writer` and `Reader` (little-endian numbers; a string or byte run is a `u32` length, then the bytes).

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | Protocol version, 1 |
| 1 | 1 | Message kind |
| 2 | 4 | Payload length `n`, `u32` little-endian, at most 16 MiB |
| 6 | `n` | Payload |
| 6 + `n` | 4 | CRC-32 (IEEE) of every byte before it, little-endian |

The receiver checks, in order: the length (`Truncated`, `TrailingBytes`, `TooLarge`), the checksum (`Checksum`), the version (`Version`), then the kind and payload (`UnknownKind`, `Payload`, including bytes left over). Each is a `FrameError`; the frame is dropped and the connection carries on. `frame_len` reads a header's length, for cutting frames out of a stream.

The first messages are `Control`: `Hello { build_id }`, `Ping { sequence }`, `Pong { sequence }`, kinds 1 to 3. A game connection does not send `Hello`: its [build id](#the-build-id) goes in its `Join`.

### The loopback

`LoopbackNetwork` is one in-process network of named listeners: `listen(name)`, `connector()`, `connect(name)`. Every message crosses as a copy of its encoded bytes, so the two ends share no Rust value and a replication bug shows in single player. A connection opens at once, loses nothing and keeps order on both channels, and refuses a datagram over 1200 bytes. Dropping a listener frees its name and closes the connections it has not accepted.

### The checks every transport passes

`placewright_transport::conformance` holds them; `transport_conformance!(fresh pair)` makes a test of each, where a `Pair` is a listener and both open ends of one connection it accepted. The transport crate runs them on the loopback; a crate with another transport turns on the `conformance` feature for its tests and runs them too. They wait for a message by polling with a short sleep, which only a test may do.

Every transport: carries messages both ways on both channels as the exact bytes sent; keeps the channels apart; hands over a damaged or truncated frame for the frame layer to reject, and carries on; keeps the order of 1000 reliable messages; carries a 4 MiB reliable message whole and refuses one over the frame's limit; delivers a datagram of exactly `max_datagram_size()` bytes and refuses one byte more with `TooLarge`, where that size is at most the loopback's 1200; delivers everything sent before a close, then the close's code and reason, at the other end, after which sends fail; and closes the other end with code 0 when one end is dropped.

### QUIC

`placewright-quic` is the transport over QUIC, through `quinn`, and a game server's WebTransport for browsers on the same port, through `wtransport` ([below](#webtransport)). It is native only: the browser client reaches the same server through the browser's own WebTransport. **Proposed:** the reliable stream's framing and its four bytes, the datagram limit, the close exchange, the timings, and keeping the `ring` provider; the certificate is marked on its own below.

| Type | Is |
|---|---|
| `QuicListener` | A game server's end, for native clients and browsers. `bind(local socket address, &ServerIdentity, QuicConfig)`, such as `127.0.0.1:0` for a port the system chooses; waits until the endpoint is ready. `address()` is what a client connects to, as of the last accept; `address_for(host)` the same through another host name, for a listener bound to every interface, with the certificate presented now. `renewals()` is told the hash of each new certificate. `accept_quic()` gives the concrete type |
| `QuicConnector` | A native client's end. `connect_quic(address)` returns a connection at once, in `Connecting` |
| `WebTransportClient` | A native client that reaches a server as a browser does, over WebTransport, trusting the hash by a browser's rules. For tests and tools; `connect_web(address)` |
| `QuicConnection` | One end of a connection, native or WebTransport. `Send`. `path_max_datagram()` is what the path took when it opened |
| `ServerIdentity` | A certificate and its private key; `generate()`, `generate_for(lifetime)`, `hash()` |
| `QuicConfig` | The timings and the certificate's lifetime and renewal, below. Tests shorten them |

**Threads.** Each endpoint has a thread of its own, `placewright-quic`, which owns a current-thread `tokio` runtime and the `quinn` endpoint: one for a listener and every connection it accepts, and one for each client connection. The caller's side never touches `tokio`, as with the [SQLite store](#the-sqlite-store). A connection's handle and its tasks share a mutex holding its state and two queues of what has arrived; `recv` pops a queue, `state` reads the state. A send is checked for size and then put on a channel to the connection's task, which writes it to the stream or sends the datagram. Sends made while connecting wait on that channel until the connection opens. A listener's `bind` is the one call that waits, as a store's `open` does: until the socket is bound and the endpoint made, so a port that cannot be used is an error of `bind`.

**The reliable channel** is one two-way stream, opened by the client, which first writes four bytes, `PWR1`, so the server sees the stream before the client has anything to say. Each message is its length as a `u32`, little-endian, then its bytes. The stream carries messages, not frames, so that any bytes sent arrive as sent, a damaged frame included, as on the loopback. A length over the frame's limit closes the connection with `PROTOCOL`. The server takes no other stream and the client none at all. `placewright_transport::stream` holds the layout, the preamble and `StreamDecoder`, which cuts messages out of whatever pieces arrive, so the native ends and the browser read the stream with the same code.

**The unreliable channel** is QUIC datagrams, one message each. `max_datagram_size()` is `QUIC_MAX_DATAGRAM`, 1100 bytes, fixed, so a message that fits once always fits. On a path of QUIC's smallest packet size, 1200 bytes, `quinn` with its 8-byte connection ids takes a datagram of 1162; the rest is margin for a peer's longer connection ids (up to 20 bytes) and for the session id a WebTransport datagram carries in front. A datagram that cannot be sent is lost, as a datagram may be.

**Accepting.** The server's TLS offers two protocol names. The listener reads which one the client chose as soon as the handshake knows it: `placewright/1` is a native client, and `h3` a browser, whose path goes to `wtransport` ([below](#webtransport)); any other is refused. A native connection is handed out once the handshake is done and the client's stream has arrived with its four bytes; a connection that does not get that far within the connect timeout is closed. Until the protocol is known the endpoint grants every connection a browser's streams, two two-way and three one-way, so a native client is granted more than its one stream; it opens no other, and one it opened would only be left unread. Dropping the listener stops it taking connections and closes those not yet accepted, with code 0; those accepted carry on, and the port is freed when the last is dropped.

**Closing.** A close is a short exchange, so that nothing sent before it is lost: the closing end's state is `Closed` at once; its task finishes its stream after what is queued; the other end, having read everything, finishes its own; and the closing end, having read that, closes the connection with the code and the reason. It waits at most the linger for the other end. An end's state turns to `Closed` only after its stream has been read to the end, so whatever arrived before the close is in the queue first. Dropping a connection closes it with code 0. Dropping the last handle of an endpoint, the listener and its connections or a client's one connection, waits for its closes and the endpoint's last packets, so that a process that exits next has said goodbye: a round trip or two when the other end answers, at most three lingers when it does not. A reason too long for one packet is cut short.

**Timings**, as named constants and the default `QuicConfig`:

| Constant | Value | Is |
|---|---|---|
| `IDLE_TIMEOUT` | 10 s | A connection that hears nothing for this long closes with `TIMED_OUT`. The smaller of the two ends' values holds |
| `KEEP_ALIVE_INTERVAL` | 2 s | How often a connection with nothing to send proves it is alive |
| `CONNECT_TIMEOUT` | 5 s | How long a connect waits for an answer before it closes with `UNREACHABLE`. A server waits as long for a client's stream |
| `CLOSE_LINGER` | 1 s | How long a closing end waits for the other to finish reading |
| `CERTIFICATE_LIFETIME` | 10 days | How long a certificate the listener makes is valid, from an hour before it is made |
| `CERTIFICATE_RENEWAL` | 7 days | How long the listener presents a certificate before it makes the next |

**Connecting to nothing** cannot fail at once over UDP: `connect` returns a connection in `Connecting`, and when nothing answers within the connect timeout it closes with `UNREACHABLE` and a reason naming the address. A host name is looked up on the connection's thread, preferring an IPv4 address; one that cannot be found closes the same way.

**Crypto.** TLS 1.3 through `rustls` with the `ring` provider, as the spikes used. `rustls` marks that provider deprecated because `ring` has no post-quantum key exchange; that needs `aws-lc-rs`, which brings a C build of its own.

#### WebTransport

A browser reaches a game server on the same UDP port as a native client, through `wtransport` 0.7 with its `quinn` feature, over the endpoint the listener owns, as [the spike](spikes.md#webtransport-and-quic-on-one-endpoint) did. A browser's connection is HTTP/3 (`h3`); once `wtransport` has accepted its session, the session is a `QuicConnection` like a native one, and the game server cannot tell them apart.

- **Accepting.** The listener hands the connection's `Connecting` to `wtransport`, which completes the handshake, HTTP/3's settings and the session's request. Every request is accepted, whatever its path and its origin: the [ticket](#tickets) is what lets a player in, as it is for a native client. The session's first two-way stream, opened by the browser, must start with `PWR1`. A browser that does not get that far within the connect timeout is dropped, and its connection ends at the idle timeout, since `wtransport` keeps its own hold on it.
- **The reliable channel** is that stream, laid out byte for byte as the native one, its preamble included. Keeping `PWR1` costs four bytes once and gives one layout and one reader for both; it also tells a stream of ours from anything else a page might open.
- **The unreliable channel** is the session's datagrams. A session's datagram carries the session's id in front, one byte for a connection's first session, so the path takes one byte less than native QUIC's: 1161 at the smallest packet size, above `QUIC_MAX_DATAGRAM`, 1100, which stays the limit for both. Headless Chrome 159 reports a `maxDatagramSize` of 1211 on this machine, and a datagram of 1100 bytes crosses from the page to the server.
- **Closing.** The close exchange is the native one, with one more step: over WebTransport the closing end writes a **close record** last on its stream, before it finishes it: `0xFFFFFFFF` where a length would be, the code as a `u32`, the reason's length as a `u32` and the reason in UTF-8, cut on a character to at most 1024 bytes, as WebTransport's own close carries. A browser learns a code and a reason from a server only this way: WebTransport closes a session with a capsule on the session's request stream, which `wtransport` reads but cannot send, and a browser told of the connection's close instead sees only that it was lost. The server then closes the connection with the code, as natively. A browser that closes its session without a record, as a closing tab does, is heard through `wtransport` with the code and reason of its session's close; one whose stream ends with no record is a close with code 0, as a session's end with none is. HTTP/3's own codes are not ours: one that ends a connection with no record is 0 for `H3_NO_ERROR` and `PROTOCOL` for the rest.
- **Codes.** A close code is a `u32` on both, so every code of the transport and of the game crosses as it is.
- **What it does not check.** The session's path and the page's origin. A server could refuse pages of other origins; nothing needs it while a ticket is what admits.

`wtransport`'s open issues, from the spike: memory a remote peer can make it take during session setup, which the connect timeout bounds in time but not in size; control-stream reads that are not safe to cancel, which the listener never cancels; and unknown HTTP/3 frames that close the connection. **Proposed:** the close record, keeping `PWR1` for browsers, and accepting any path and origin.

#### Certificates and addresses

A game server makes a self-signed certificate when it starts (`ServerIdentity::generate`), and its address carries the certificate's SHA-256 hash. A native client accepts exactly the certificate with that hash, whatever name and dates it holds, and still checks the handshake's signature with that certificate's key, so only the holder of the key can answer. There is no mode that trusts any certificate. The certificate is an ECDSA P-256 key valid from an hour before it is made for `CERTIFICATE_LIFETIME`, 10 days, which is what a browser asks of a certificate it is given by hash (`serverCertificateHashes`: ECDSA P-256, valid now, for at most 14 days in all), so the same certificate serves WebTransport. A browser, unlike a native client, also refuses it once its dates have passed.

A QUIC address is `quic://<host>:<port>/sha256:<hash>`: the host a name, an IPv4 address or an IPv6 address in brackets; the port not 0; the hash 64 hexadecimal digits, either case. For example `quic://127.0.0.1:50123/sha256:9f86d0…` (64 digits in full). An address without a hash does not parse. This is what a launcher puts in a `ServerAddress`, from `QuicListener::address` or `address_for`. `QuicAddress` and `CertificateHash` are in `placewright_transport::address`, which is client-safe, so the browser client reads the same form.

**One address for both kinds of client. Proposed.** A browser derives what it needs from the same address: the URL `https://<host>:<port>/` (`QuicAddress::webtransport_url`) and the hash's 32 bytes as its `serverCertificateHashes`. So the join answer, the login wire and `ServerAddress` are unchanged, and `WIRE_REVISION` with them. The other way, two addresses in the answer, would carry the same host, port and hash twice; it is worth it only once a server is reached by browsers at another host or port than native clients, such as behind a proxy, which nothing needs.

**Renewal.** The listener makes a new certificate every `CERTIFICATE_RENEWAL`, 7 days, and presents it to every connection from then on; a connection already open keeps the one it was made with, whatever its dates, since TLS checks a certificate only in the handshake. The new hash is a new address: `renewals()` tells the `place` command, which writes the [control line](#the-launchers-control-lines) `address` again; the launcher's reader takes it as where that server is now, `RunningServer::address` and the launcher's `servers` give it, and the coordinator takes it at its next `poll`, which every join makes first. So a join is answered with the certificate presented now. A server run by hand writes the new address on standard error. **Proposed:** the 7 days, which leave three before the certificate ends for a clock or a coordinator that is behind.

A client given the old address in the moment around a renewal, between the server making the certificate and the coordinator's next poll (about 20 milliseconds), or holding an answer while it connects, finds the server presenting the new certificate, and its connection closes with `HANDSHAKE_FAILED`; joining again gives the new address. A server presents one certificate at a time, and a client names none in its handshake for the server to choose by, so the old one cannot be kept for a grace period.

The choice and its alternatives:

| Way | For | Against |
|---|---|---|
| Self-signed, hash in the address (chosen) | Nothing to set up; works with no domain name; the coordinator already hands the client the address with the ticket, so the hash travels on a channel the client trusts; browsers accept the same certificate by hash | The address is long. A certificate lives as long as the server process, and a browser refuses one past 14 days |
| A certificate from a public authority, checked against the system's roots | What browsers and clients trust everywhere; the address is a plain host and port | Needs a domain name and renewal; nothing for a developer hosting from home |
| A private authority of the developer's, its certificate given to clients | One trust root for many servers | Clients must be given and keep it; browsers will not take it without installing it on the machine |
| Trust on first use | No hash to carry | The first connection is unprotected; a changed certificate needs a rule for what to do |

What later slices need:

- **Across machines (M6 slice 7).** The listener binds every interface and the launcher writes the address with the host clients reach it by, through `address_for`. The hash way works unchanged across a network. A server with a domain name may want an authority's certificate: that is an address with no hash, checked against the system's roots, which is not built.
- **Browsers (M7).** A browser needs the page's origin to be secure, and either an authority's certificate for the server's name or, as here, a hash with a certificate of at most 14 days, which renewal keeps current however long the server runs.

### The browser's side

`placewright_transport::web`, built for `wasm32` only, is the browser client's transport: `WebTransportConnector` and the `WebTransportConnection` it gives, behind the same traits, over the browser's own `WebTransport`. Its bindings to the browser's objects are declared in the module with `wasm-bindgen`, so it needs no unstable `web-sys` feature; the browser's promises run with `wasm-bindgen-futures`' `spawn_local`, and what arrives waits in queues for `recv`. It is not `Send`. The [browser client](#the-browser-client) connects through it.

What a browser client does, step by step, as the browser client does it and as a check page does it again in plain JavaScript (`crates/server/tests/browser/check.js`):

1. **Log in and join.** From a page on a secure origin, `POST /v1/join` to the coordinator with a `ToCoordinator::Challenge` [frame](#the-frame) (`application/octet-stream`), then with a `ToCoordinator::Join` carrying the guest's proof: an Ed25519 signature of `proof_message` with the [guest's key](#identity). WebCrypto's Ed25519 does it in Chrome 159; the browser client signs in its module. The answer's `Joined` holds the server's `quic://` address and the ticket.
2. **Open the session.** `new WebTransport("https://<host>:<port>/", { serverCertificateHashes: [{ algorithm: "sha-256", value: <the 32 bytes of the address's hash> }] })`, and wait for `ready`. A hash that is not the server's fails `ready` (`Opening handshake failed`), and so does a server that does not answer: the browser does not tell the two apart, and the module closes with `UNREACHABLE` for both, after at most `CONNECT_TIMEOUT_MS`, 5 seconds.
3. **Open the stream.** `createBidirectionalStream()`; write `PWR1`, then each message as its length (`u32`, little-endian) and its bytes. Writes are queued by the stream in order, so none is awaited. Messages sent while connecting are written once the stream is open.
4. **Join the game server.** The first message is `ToServer::Join` with the build id and the ticket; the server answers with the tree and then `LocalPlayer`, as for a native client.
5. **Read.** The stream's chunks go through `StreamDecoder` with close records allowed. Datagrams are `datagrams.readable`, one message each; send them on `datagrams.writable`, at most 1100 bytes.
6. **Close from the browser.** Write the close record and close the writer (the stream's end), wait until the server's stream ends, at most `CLOSE_LINGER_MS`, 1 second, then `close({ closeCode, reason })` on the session.
7. **Closed by the server.** The server's stream ends after its close record: everything it sent is queued, the state turns `Closed` with the record's code and reason, and the writer is closed in answer. A session that ends with no word on the stream (`closed` rejects) is a lost connection, closed with `TIMED_OUT`.

The checks of [M7 slice 3](roadmap.md#m7-browser-client-l) are `crates/server/tests/browser.rs`, ignored by default and run by `bash scripts/browser-check.sh`, which first builds the browser client with `scripts/build-web.sh` and a client pack of the engine's assets with `placewright pack`, and names their folders in `PLACEWRIGHT_WEB` and `PLACEWRIGHT_PACK`; it needs Chrome (`PLACEWRIGHT_CHROME` names it if it is not where Chrome usually is) and the WASI SDK. Each starts `run` with `--plain-http` on `127.0.0.1`, which a browser counts as a secure origin, and `--web-root` holding a page, opens the page in headless Chrome with a profile of its own under the target folder, and reads the page's console from Chrome's log.

- **The protocol, in plain JavaScript.** Two guests join with tickets; one's movement reaches the other as datagrams; a datagram of 1100 bytes reaches the server; a join with no ticket is closed with `TICKET_MISSING` and its reason, carried in the close record; a wrong hash is refused.
- **The browser client.** The game server runs the saved Baseplate when it is at `places/01-baseplate` or where `BASEPLATE` names it, and a small place otherwise. `client-check.html` holds the client's own page, `index.html?join`, in a frame, with WebGPU allowed, and the pack in `pack` beside it. It waits until the client has joined and has instances from the server, then until 120 frames later every image the picture names has come from the pack. It reads the canvas through the page's `snapshot`, checks the picture is not nearly one colour, and calls `leave`. The test writes the picture to `<target>/tmp/browser/client/browser-client.png`: with the Baseplate it shows the sky, the baseplate, the spawn location and the player's own character.

Each passes only if its page finishes and the coordinator's log shows each user given a ticket, let in by the game server (`user <id> joined`) and leaving. `scripts/check.sh` runs neither, so the checks pass on a machine without Chrome; a CI runner would also need Chrome's sandbox to start there.

## The roles

`placewright-roles` holds four of the [roles](project-overview.md#roles) as traits, the plain data they exchange, and an implementation of each that lives in the caller's process. The transport is its own crate. A tier is a wiring of the roles made once at startup; code after startup holds a `dyn` role and cannot tell which implementation it has.

The crate is client-safe and depends on nothing. An implementation that needs a file, a thread, a socket or a process lives in a crate that is not client-safe.

The traits are synchronous and single-threaded, like the rest of the engine: no method waits, and none needs `Send`. An implementation that crosses a thread or a network does its waiting behind the trait. An answer that takes time is asked for in one call and collected by a later one, as the data store's is. This keeps the interfaces, and the client, free of `tokio`.

### Ids

| Type | Holds | Is |
|---|---|---|
| `GameId` | `u64` | One game: its places and their shared data. Every data key, registry entry and join carries it |
| `PlaceId` | `u64` | One place of a game |
| `UserId` | `i64` | `Player.UserId` |
| `ServerId` | `u64` | One running game server. The coordinator gives them out and never gives one twice |
| `ServerAddress` | `String` | Where a client reaches a game server. Only the launcher that made it and the transport that connects to it read it |

Game, place and server ids are numbers, as `game.GameId` and `game.PlaceId` are on Roblox. A place opened from a file is place 0 of game 0, as an unpublished place is there.

### Coordinator

```rust
trait Coordinator {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError>;
    fn leave(&mut self, game: GameId, server: ServerId, user: UserId);
    fn servers(&self, game: GameId) -> Vec<ServerRecord>;
    fn report(&mut self, report: &ServerReport);
    fn poll(&mut self);
}
```

- A `JoinRequest` is a game, a place and the user's `UserRecord`, as the [identity role](#identity) gave it. A `JoinAnswer` is the server's id, its address and a [ticket](#tickets) for the user's seat there, new with every answer.
- `join` answers, in order: the server of that place the user already has a seat in; the first server of that place with room, where the user gets a seat; a new server, started by a launcher. It fails with `UnknownPlace`, `NoLauncher` or `Launch`.
- `leave` is a game server's word that a user has left it. A server that empties is asked to stop and is marked `closing`, and takes no more players, as Roblox closes a server once it is empty. A developer can have a place keep its empty servers instead: `WhenEmpty::Keep`, set per place with `set_when_empty`, leaves the server running for the next players.
- `servers` lists one game's `ServerRecord`s: game, place, server, address, the users seated, the most it takes, and `closing`.
- `report` is a launcher's word that a server has exited, and the server is forgotten. Word of a server it does not know changes nothing, so the same exit may be told twice.
- `poll` asks every launcher what has exited, in case one could not say so itself, and forgets the servers of a launcher that does not answer. It also takes each server's address anew from its launcher's `servers`, since a server can move, as a QUIC server does with each [new certificate](#certificates-and-addresses). `join` polls first, so a server that has exited is never given out, and one that has moved is given out where it is now.

`InProcessCoordinator::new(issuer)` holds its launchers directly and signs tickets with the `TicketIssuer` it is given. `add_launcher` gives it one; `add_place` makes a place of a game known, with the most players one server takes. A new server goes to the launcher running the fewest.

### The coordinator's link

A client does not hold a `Coordinator`: it holds what it may ask of one, through a link that never waits.

```rust
trait CoordinatorLink {
    fn ask_join(&mut self, game: GameId, place: PlaceId);
    fn poll_join(&mut self) -> Option<Joined>; // Result<(JoinAnswer, UserRecord), String>
    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool;
}
```

- `ask_join` hands over a join, with this build's id and the link's login, and returns at once; `poll_join` returns the answers in the order asked, once each has arrived: the server and its ticket and who the login proved, or words for the player.
- `poll_left` is asked once the client's connection to its server has closed: whether the coordinator is done with the user's seat as far as the client can see. The game server tells the coordinator of the leave itself; this is only how long the client waits before it goes.
- `InProcessLink::new(coordinator, identity, login)` holds a coordinator and an identity role in the client's own process. An ask is [`admit`](#identity)ted at once and its answer kept for the next poll; `poll_left` is true once the server has gone from the coordinator's list, or the user has left it and it is not closing.
- `HttpsCoordinator::new(client, guest key)`, in `placewright-http`, asks a coordinator elsewhere through [its API](#the-coordinators-api) on a thread of its own, `placewright-coordinator`: a challenge, then the join with the guest's proof. Its `poll_left` is true at once.

### Launcher

```rust
trait Launcher {
    fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError>;
    fn stop(&mut self, game: GameId, server: ServerId) -> Result<(), LaunchError>;
    fn servers(&self) -> Vec<ServerStatus>;
    fn report_to(&mut self, sink: ReportSink);
    fn watch(&mut self);
    fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable>;
}
```

- A `ServerSpec` is the game, the place, the id the coordinator has given the new server and the `TicketKey` the server checks tickets with.
- `servers` lists every server the launcher runs, as a `ServerStatus`: game, place, server, the address it is at now and a state, `Running` or `Stopping`.
- `stop` asks a server to stop. It stays listed as `Stopping` until it is seen to have exited.
- An exit reaches the coordinator two ways. The launcher calls back: `watch`, its own look at its servers, forgets the ones that have exited and tells each to the sink given by `report_to`, as a `ServerReport`: game, server, and `Stopped` (it was asked to), `Finished` (it ended by itself) or `Failed` with the error. And the coordinator polls, in case the launcher has died: `poll` looks as `watch` does and returns every report not yet returned, or `Unreachable`.
- A launcher in the coordinator's process cannot call it in the middle of the coordinator's own call, so `InProcessCoordinator` gives each launcher a sink that holds the word until that call is over.

A server that still runs but has stopped answering is not told apart from a healthy one yet.

`InProcessLauncher::new(start)` starts a server by calling `start` with the spec; an error is a `LaunchError`, `Failed` with words or `Full` when the launcher has no room for another server, such as no free port. What comes back is a `RunningServer`, which is what a server is to this launcher: its `address`, which may change while it runs, `stop`, and `exited`, which is `None` while it runs. So the caller's wiring says what a server is: a game in the same thread, a thread, a child process.

### Tickets

A ticket is what lets a user into the server a join was answered with: signed by the coordinator, checked by the game server itself with no call back to the coordinator. The roles crate holds what every side shares: `Ticket`, bytes; `Seat`, what a ticket gives (game, place, server, user id, `Name` and `DisplayName`); `TicketKey`, a 32-byte public key; and the trait the coordinator signs through:

```rust
trait TicketIssuer {
    fn issue(&mut self, seat: &Seat) -> Ticket;
    fn key(&self) -> TicketKey;
}
```

`placewright-ticket` holds the one scheme, and it is not client-safe. A client carries a ticket as bytes it does not read and links none of it.

- **Scheme.** Ed25519 through `ed25519-dalek`. `TicketSigner` holds the private key and implements `TicketIssuer`; `TicketSigner::generate` draws the key from the operating system's randomness through `getrandom`. `TicketGate` holds the public key and the game, place and server it guards. It is a signature with a key pair, so that a server, on whatever machine it runs, can check tickets and cannot make one; a shared secret (HMAC) would be simpler but would let any server mint tickets for every other.
- **Time.** Neither side reads the wall clock. Each is handed a `Clock`, milliseconds since the Unix epoch, at startup; the player's reads the machine's clock, and tests hand in one they move. A ticket admits for `TICKET_LIFETIME_MS`, 30 seconds, from when it is issued.
- **Nonce.** 16 bytes: 8 drawn at random when the signer is made, then a count of the tickets it has issued. No two tickets share one.

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | Version, `TICKET_VERSION`, 1 |
| 1 | 8 | Game id |
| 9 | 8 | Place id |
| 17 | 8 | Server id |
| 25 | 8 | User id, as the `i64`'s bits |
| 33 | 4 + n | `Name`: a `u32` length, then UTF-8 |
| | 4 + m | `DisplayName`, the same way |
| | 8 | Issued at, in milliseconds |
| | 8 | Expires at: the first moment it no longer admits |
| | 16 | Nonce |
| | 64 | Ed25519 signature of every byte before it |

Numbers are little-endian, written with the transport's `Writer` and read with its `Reader`, as a payload is.

`TicketGate::admit(bytes)` returns the seat or a `Refusal`, checking in this order: empty is `Missing`; bytes that do not read as a whole ticket of this version are `Malformed`; a signature that does not match (`verify_strict`) is `Altered`; a clock at or past the expiry is `Expired`; another game, place or server is `Elsewhere`; a nonce it has admitted before is `Used`. It keeps the nonce of each ticket it admits until that ticket expires, so one ticket admits one connection.

### Data store

```rust
trait DataStore {
    fn request(&mut self, request: DataRequest) -> RequestId;
    fn poll(&mut self) -> Vec<(RequestId, DataResult)>;
}

enum DataRequest {
    Get(DataKey),
    Set(DataKey, Vec<u8>),
    Remove(DataKey),
    WriteIf { key: DataKey, expected: Option<Version>, value: Option<Vec<u8>> },
}

enum DataReply {
    Got(Option<Entry>),
    Stored(Version),
    Removed(Option<Entry>),
    Written(Option<Version>),
}

type DataResult = Result<DataReply, DataError>;
```

The store is asked and polled, as a connection is sent on and received from: `request` hands a request over and returns its id at once, before anything is done, and `poll` returns the replies that have arrived since the last call. Neither waits, so a slow store never holds up a frame.

- A `DataKey` is the game id, the store's name, its scope and the key: the last three are the arguments of `GetDataStore` and `GetAsync`.
- A value is bytes the store does not read. An `Entry` is a value and its `Version`.
- Every write gives a key a version it has never had, even after the key was removed, so a stale version never matches.
- `WriteIf` writes, or removes when the value is `None`, only if the key is still at the `expected` version; `None` expects it absent. The check and the write are one step. Otherwise it fails with `DataError::Conflict`, holding what is there.
- A request that could not be carried out is answered with `DataError::Failed`. Every request gets exactly one reply.
- **Order:** one store carries out its requests in the order they were made, whatever their keys, and `poll` returns the replies in that order. A read made after a write sees it. Two stores on the same data are not ordered with each other; a version check is what keeps them apart.
- A `RequestId` is a number one store gives once. Replies go to whoever polls the store, so a store has one owner, who routes each reply by its id. A script call that yields keeps its id and is resumed when the reply is polled.

`Update` is what `UpdateAsync` needs, as a state machine over those requests. `Update::start(store, key)` asks for the read. The owner hands the reply to the request `waiting()` names to `step(store, reply, change)`, which returns `None` if it made another request, or the outcome: what the key holds afterwards, or the error. `change` makes the new value from the old; returning `None` writes nothing. A write that loses makes the value again from the entry its conflict holds, with no second read, so `change` runs once for the read and once more for each write lost.

`MemoryDataStore` keeps the entries in a map and is gone when it is dropped. It carries a request out at the next `poll`, never inside `request`, so code written against it cannot come to need an answer at once.

`placewright_roles::conformance` holds the checks every data store must pass; `data_store_conformance!(fresh store)` makes a test of each. The roles crate runs them against `MemoryDataStore`; a crate with another store turns on the `conformance` feature for its tests and runs them too. `conformance::Blocking` wraps a store and waits for a reply by polling with a short sleep. It is for tests and tools only: nothing in a game waits for a store.

#### The SQLite store

`placewright-store` is not client-safe. `SqliteDataStore::open(file)` opens a store in one SQLite file, making the file and the schema if they are not there; `open_in(folder)` makes the folder and opens `data.sqlite` in it. It touches no other file but those SQLite keeps beside it.

| Table | Columns | Holds |
|---|---|---|
| `entries` | `game` integer, `store` text, `scope` text, `key` text, `value` blob, `version` integer; the first four are the primary key | One row for each key that has a value |
| `versions` | `id` 0, `last` integer | The last version given out, to any key |

- A write takes the next number from `versions` in the same transaction, so a version is never given twice, to any key, even after a removal or a restart.
- `Set`, `Remove` and `WriteIf` each run in one `BEGIN IMMEDIATE` transaction, which takes the file's write lock before reading, so another connection cannot write between the version check and the write. A conflict rolls back.
- A game id is kept as the signed 64-bit number with the same bits, since SQLite's integers are signed.
- The schema's version is SQLite's `user_version`, 1. Opening a file with a newer one fails.
- The file is in WAL mode with full sync, and a write waits up to 5 seconds for another connection's.
- Queries are `sqlx::query` with binds, not the macros that need a database at build time. `sqlx` has only `sqlite-bundled` and `runtime-tokio`: SQLite is compiled in, and no system library is needed.

Each store has a thread of its own, `placewright-store`, which owns a current-thread `tokio` runtime and the one connection. `request` puts the request on a channel to it; the thread carries the requests out one at a time and puts each reply on a channel back, which `poll` empties. The store's own side never touches `tokio`, so it works inside a runtime as well as outside one.

- **Opening** is the one call that waits: `open` returns once the thread has opened the file and made the schema, so a file that cannot be used is an error of `open`.
- **A failed query** is a `Failed` reply to that request, and the thread carries on with the next. If the thread itself is gone, every request not yet answered is answered `Failed`.
- **Dropping** the store carries out every request already made, then stops the thread and closes the file. The drop waits for that, so a write asked for just before it is in the file, even if its reply was never polled. At worst that is the busy wait of each queued write.
- `SqliteDataStore` is `Send`. The trait does not require it.

Each game server holds its own `SqliteDataStore`, opened on the game's file in its own thread, and polls it once a turn; servers of one game are kept apart by the file's write lock and the version check, as two processes would be. Nothing asks it for anything yet.

### Identity

```rust
trait Identity {
    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError>; // default: Unsupported
    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError>;
}

trait UserRecords {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String>;
}
```

A `Login` is what a user shows: `Local`, whoever is at the machine, or `Guest`, a `GuestProof`. A `UserRecord` is the user id, `Name` and `DisplayName`. A user id is not within a game: it is the same user in every game. The [account model](project-overview.md#version-1-scope) holds: a user id is a record the identity role keeps, and what a user proves themselves with is a `Credential` attached to it. The one kind is `GuestKey`, a 32-byte Ed25519 public key; other kinds join the enum later, and saved data never sees a credential.

`LocalIdentity` answers every local login with one fixed user, by default `Player` with the id 1, and takes no other kind. Single player keeps it: the overview gives a fixed local user to that wiring, and a guest key would add a file and a step that prove nothing when nobody else can join.

**The guest's key.** `placewright-login`, which is client-safe, holds the client's half. `GuestKey` is an Ed25519 key pair made from a 32-byte seed; the seed is all that is kept, in a `KeyStore`: `load` gives the seed kept or none, and `keep` keeps a seed unless one is kept already and returns the one kept, so two runs that start at once end with one key. A seed that is there but does not read is an error, never replaced, since it stands for a user. `GuestKey::load_or_make(store, random)` loads the key or makes one from `random`, the platform's secure randomness, which the crate does not draw itself, so it builds for the browser, where the store is the page's storage ([M7 slice 4](roadmap.md#m7-browser-client-l)). `MemoryKeyStore` is for tests.

A native client keeps it in `guest.key` in the game's save folder: `placewright_store::guest_key(folder)` with `GuestKeyFile`. The file is two lines, each with a line end: the form and its protection, `placewright guest key 1 dpapi-user` or `placewright guest key 1 plain`, then the payload in lower-case hexadecimal digits. A new key is made with `create_new`, so it never overwrites another run's.

- **Windows:** `dpapi-user`. The payload is the seed wrapped with DPAPI, `CryptProtectData` for the current user, not the machine, with the entropy `placewright guest key 1` so the blob is good for this purpose alone, and no dialog ever. The calls are in `crates/store/src/dpapi.rs`, the one module where `unsafe` is allowed.
- **Linux and other Unix:** `plain`. The payload is the seed itself, in a file made with mode 600, readable by its owner alone. There is no keyring.

What it stops: a copy of a Windows key file, from a copied folder, a backup or another account on the machine, is no use; only the Windows account that made it, on that machine, unwraps it. What it does not stop: software running as the same user, which unwraps it as the game does, and on Unix anything that reads the user's files as that user or as root. Since the key is tied to the Windows account, a guest no longer moves with the save folder to another machine or account, and a Windows reinstall, or a password reset by an administrator, loses it.

Reading a file:

1. A file in the first form, the seed alone as 64 hexadecimal digits, is read, and so is a `plain` file on Windows. Either is rewritten in the form this platform writes: a new file `guest.key.<process id>.new` beside it, written and synced, then renamed over it, so a whole key is on disk at every moment. If the rewrite fails, the key is used as it is, and the next run tries again. The key is the same before and after.
2. A file in the form this platform writes is not rewritten.
3. A file that cannot be read is an error, and is left as it is, since it stands for a user. A `dpapi-user` file that does not unwrap, made by another account or machine, or damaged, says so and says to play from the account that made it or delete the file to play as a new guest; on Unix, a `dpapi-user` file says it was made on Windows. A first line from a newer version, or a protection this version does not know, says which.

**The proof.** A login is a challenge and its answer:

1. The client asks for a challenge for the game. The identity role gives 32 random bytes and remembers them with the game and the time they expire.
2. The client signs `proof_message(LOGIN_PURPOSE, game, challenge)`: the purpose `placewright guest login 1` as a `u32` length and the UTF-8, the game id as a `u64`, then the 32 bytes, little-endian, with the transport's `Writer`. A `GuestProof` is the game, the public key, the challenge and the 64-byte signature. The purpose and the game in what is signed keep a signature made for one thing from being good for another.
3. The identity role checks, in this order: a challenge it did not give out, or gave out and has had answered, is `UnknownChallenge`; a clock at or past its expiry is `ChallengeExpired`; a proof for another game than the challenge's is `WrongGame`; a public key that is no Ed25519 point, or a weak one, is `BadKey`; a signature that is not the key's (`verify_strict`) is `BadSignature`. A challenge is spent by any answer, good or not. Each is a `LoginRefusal` in `LoginError::Refused`.
4. On success the user is the one the key is attached to, made the first time the key is seen.

`GuestIdentity` in `placewright-identity`, which is not client-safe, is that role: `GuestIdentity::new(records, clock)` with a `Box<dyn UserRecords>` and a `Clock` in milliseconds, as the ticket crate's; challenges are drawn through `getrandom`. A local login is `Unsupported`: to a coordinator others reach, nobody is whoever is at the machine. It holds at most `MAX_WAITING`, 10,000, challenges waiting at once, forgetting the expired ones as it gives out the next, and refuses one more as `Busy`. A challenge is good for `CHALLENGE_LIFETIME_MS`, 30 seconds. It keeps the waiting challenges in its own memory, so two identity processes cannot share them yet.

**The records.** `UserRecords::user_for` finds the user a credential is attached to, or makes one, in one step, so that two logins with the same new key at once give one user. It is asked only at login, never in a frame, so it answers at once and an implementation that crosses a thread waits behind it. User ids are positive and count up from 1, as Roblox's are, and are never given twice. A guest's `Name` is `Guest` and its id, as `Guest12`, and its `DisplayName` the same, as Roblox's is the user name until the user sets one. `MemoryUserRecords` keeps them in a map. `SqliteUserRecords` in `placewright-store` keeps them in a file of their own, `users.sqlite`, apart from the game's data, since they are the coordinator's and not a game server's; `open(file)` and `open_in(folder)`, as the data store's. It has a thread of its own with its connection, like the data store, and `user_for` waits for that thread's answer, so a caller in an async runtime calls it where blocking is allowed.

| Table | Columns | Holds |
|---|---|---|
| `users` | `id` integer primary key `AUTOINCREMENT`, `name` text, `display_name` text | One row a user. `AUTOINCREMENT` never gives an id twice, even after the highest is removed |
| `credentials` | `kind` text, `id` blob, `user` integer; the first two are the primary key | One row a credential: `guest-key` and the 32 bytes |

A new user is made in one `BEGIN IMMEDIATE` transaction: the row in `users`, its names from its id, and the credential. The schema's version is `user_version` 1, and the file has the data store's settings: WAL, full sync, a 5-second busy wait.

**Joining as a client.** A `JoinRequest` names its user and is trusted: in-process wiring and a game server asking on a player's behalf make it. A client makes a `ClientJoin` instead, which names nobody: its build id, the game, the place and its `Login`. `admit(identity, coordinator, &client_join)` takes it in this order, and returns the `JoinAnswer` and the user:

1. Another build is refused, `AdmitError::WrongBuild`, before anything else, so no challenge is spent and no server started. See [the build id](#the-build-id).
2. A guest's proof for another game than the join's is refused as `WrongGame`.
3. The identity role logs the client in; a refusal is `AdmitError::Login`.
4. The coordinator answers the join for that user; a failure is `AdmitError::Join`.

`Display` of an `AdmitError` is words for the player.

**Proposed:** that the join carries the proof itself, and the coordinator's process hands it to the identity role, rather than the identity role handing out a signed session token the coordinator checks. For: one key fewer to make and hand round; nothing long-lived that a thief could replay; a separate identity process later is the coordinator passing the proof on, and the challenge is spent there, so a proof still logs in once. Against: a challenge and its round trip for every join, and a call from the coordinator to the identity role for each once they are apart. A session token can be added when a login costs more, as a platform account's would. Also proposed: user ids counting up from 1, the 30-second challenge, the bound of 10,000 waiting, the purpose string, the `Guest<id>` names, the key file's form and the DPAPI entropy string, and the records' own file.

**Over the wire.** `placewright_login::wire` holds the requests and answers between a client and its coordinator as [frames](#the-frame), so whatever carries them, an HTTPS body or a call in one process, carries bytes. **Proposed**, as the replication messages are.

| Message | Kind | Holds |
|---|---|---|
| `ToCoordinator::Challenge` | 1 | The build id, the game |
| `ToCoordinator::Join` | 2 | The build id, the game, the place, and the `GuestProof`: its game, key, challenge and signature |
| `FromCoordinator::Challenge` | 1 | The 32 bytes |
| `FromCoordinator::Joined` | 2 | The server id, its address, the ticket, and the user: id, `Name`, `DisplayName` |
| `FromCoordinator::Refused` | 3 | A code and words for the player |

Every request starts with the build id, a string, and keeps it there. A local login has no form on the wire, so only a guest's proof reaches a coordinator from outside.

- `serve(identity, coordinator, request) -> answer` is the coordinator's side, one call from a request's bytes to the answer's. A request that does not read as a frame of this build, or of another build id, is refused as `WRONG_BUILD` (1); a refused login as `LOGIN` (2); a join that fails after the login as `JOIN` (3). The codes are in `placewright_login::wire::refusal`.
- The client's side: `challenge_request(game)`, `join_request(key, game, place, challenge)`, and `read_challenge` and `read_joined`, which turn a refusal or an answer that does not read into an error of words for the player.

### The build id

Every client, game server and coordinator knows its build's id, `placewright_roles::BUILD_ID`, and refuses another: the coordinator before a login or a server, the game server before a ticket. **Proposed:** until the packager stamps one, the id is `dev-`, the workspace's version, `-wire` and `WIRE_REVISION`, as `dev-0.0.0-wire1`. `WIRE_REVISION` in `crates/roles/src/build.rs` is raised by one whenever anything that crosses changes: the frame, the replication messages, the ticket, the login messages. A test, `crates/login/tests/wire_revision.rs`, encodes a sample of each with a ticket and sums them, and fails until the revision is raised and the sum recorded. `PLACEWRIGHT_BUILD_ID` set when the roles crate is compiled replaces the id; that is how the packager will stamp one id on every output of a build ([M8](roadmap.md#m8-packager-m)). It is read by `option_env!` at compile time, which the [tier guard](#the-tier-check-guard)'s `env-read` rule does not cover: it is fixed in the binary, the same in every tier, and nothing at run time can switch it. No build script runs and nothing is fetched.

So two builds with the same version and the same wire are the same build until the packager stamps them: they can talk, so letting them is harmless. Builds that cannot talk always differ.

What a player is told, the same whichever end found it out: `This copy of the game is a different version from the server's (yours is build X, the server's is build Y). Get the current version of the game and try again.` A request or join that does not read at all, which a client of the same build never sends, gets: `This copy of the game cannot talk to the server, which is build Y: it is probably a different version. Get the current version of the game and try again.`

### The player's wiring

The player's `roles` module is the one place that chooses implementations. `Roles::single_player` builds a `TicketSigner` with a new key, a `LocalIdentity`, an `InProcessLauncher`, an `InProcessCoordinator` that signs with that signer and knows the one place, with room for one player, and a `LoopbackNetwork`, whose connector it hands out as a `dyn Connector`.

The launcher starts each game server on a thread of its own:

1. It listens on the network at `local:` and the server's id, the address the coordinator answers a join with, so a client can connect the moment the join is answered.
2. `host::ServerThread::spawn` starts the thread, named `game server` and the address, with a start function that captures only what is `Send`: the spec, the setup, the listener, the save folder and a channel back to the coordinator. On the thread it reads the place file into a tree of its own, opens its own `SqliteDataStore` in the save folder, makes a `TicketGate` from the spec's key, starts the [`GameServer`](#client-and-server) and runs the `--server-script` files. `spawn` returns once the start function has: a server that cannot start, or that panics starting, is an error of `start`, and the join fails with it.
3. The thread then gives the server turns until it is asked to stop: takes what its clients sent, runs the steps its own `Pace` on the machine's clock says are due, tells each client what changed, polls the data store, and sleeps until the next step is due, at least 1 and at most 50 milliseconds.

`ServerThread` is what the launcher holds as a `RunningServer`. `stop` sets a flag the thread reads before every turn. `exited` is `None` while the thread runs; once it has ended it is `Ok` if it was stopped, and `Err` with the panic's message if it panicked, which the launcher reports as `Exit::Failed`. A failed server also marks the run failed, as a script error does. Dropping a `ServerThread` stops it and waits for its thread, so the server's data store is closed before the process goes on.

`host::serve` is that loop, and the [server executable](#the-server-executable) runs it in its main thread.

A server reaches the coordinator through the `NoticeSink` in its [`Door`](#joining-a-server): a `ServerNotice` such as `Left { game, server, user }`. Here the sink puts the notice on a channel to the main thread, and `hearing::Hearing`, in `placewright-server`, wraps the `InProcessCoordinator` and hears the channel at the start of every call that can change anything, `poll` among them, as `leave`. The roles hand the client an `InProcessLink` over it, with the `LocalIdentity` and `Login::Local`. The [`run` command](#the-run-command) hears its child processes the same way.

`Roles::joining(coordinator, game key, save folder)` is the wiring of a client that joins a coordinator elsewhere, chosen by `--join`: an `HttpsCoordinator` that trusts the [game key](#the-game-key) and logs in as the guest whose key `placewright_store::guest_key` keeps in the save folder, and a `QuicConnector`. No place file is read and no server runs in the process. The save folder is `--save`, or `PlaceWright/<host>_<port>` of the coordinator in the user's application data. **Proposed:** the flags `--join` and `--game-key`, and that default folder until the packager names the game.

Either way the player then does the same: asks the link to join game 0, place 0, polls until the answer comes (at most 90 seconds, since a coordinator elsewhere may start a server first), connects, and when the window closes waits on `poll_left`. A refusal ends the run with its words for the player.

### The server executable

`placewright-server <command>` is the headless build: the `placewright-server` crate's binary, which links no renderer and no window and builds for Linux and Windows. It takes its role from a command, as the [output modes](project-overview.md#output-modes) list them; `place` and `run` are built.

`placewright-server place <place> [--listen <address>] [--host <host>] [--ticket-key <hex>] [--game-id N] [--place-id N] [--server-id N] [--save <folder>] [--server-script <file.luau>]... [--steps N] [--seconds S] [--launched]` runs one game server in the main thread. `crates/server/src/place.rs` is its startup and the one place it chooses implementations. It reads the place file into a tree, opens a `SqliteDataStore` in the save folder, makes a `TicketGate`, starts the `GameServer`, runs the `--server-script` files, and then gives it turns with `host::serve` as the player's server thread does, with no client needed.

- `--listen` is where clients connect, by default `local:` and the server id. `listen` in `place.rs` is the seam where the transport is chosen: a `local:` address is a loopback network of the process's own, which nothing outside it reaches; an IP address and a port, such as `127.0.0.1:0` for a port the system chooses, is a `QuicListener` with a [certificate made now](#certificates-and-addresses), and the address clients are given is `quic://` with its hash. `--host` names the host clients reach it by, for a server bound to every interface (`address_for`).
- `--ticket-key` is the coordinator's public key for tickets, as 64 hex digits. With none the server checks against a key it makes and throws the private half of away, so it admits nobody.
- `--game-id`, `--place-id` and `--server-id` are the ids the coordinator gave the server, 0 by default. A ticket for others is refused.
- `--save` is the folder of the game's SQLite file; by default the player's, `PlaceWright/<place file name>` in the user's application data.
- A server's word for the coordinator, `ServerNotice`, is written to standard error when it was started by hand.
- It runs until it is asked to stop, or once `--steps` steps have run (a turn may run a step or two past) or `--seconds` have passed on the machine's clock. It says on standard error where it serves and how many steps ran. `print` goes to standard output, warnings and errors to standard error, and the command fails if anything was written as an error.
- **Stopping.** Ctrl+C (on Unix also the signals that ask a process to end, through `ctrlc`) or a line `stop` on standard input asks it to stop; it finishes its turn, and dropping the server closes its data store, which carries out every write already asked for. Standard input that ends asks nothing, so a server run with no input runs on.
- **Launched.** With `--launched` it is a launcher's child and speaks the [control lines](#the-launchers-control-lines): it writes where it listens and each `ServerNotice` on standard output, sends what scripts print to standard error instead, and stops too when its standard input ends, so a launcher that dies takes its servers with it.

**Proposed:** the flags, and that `place` takes a place file until the server pack names places by id.

### The `run` command

`placewright-server run <place> [--listen <ip:port>] [--plain-http [--allow-plain-http-on-network]] [--certificate <file> --private-key <file>] [--game-id N] [--place-id N] [--max-players N] [--keep-empty-servers] [--server-bind <ip>] [--server-ports <first>-<last>] [--server-host <host>] [--save <folder>] [--server-script <file.luau>]... [--web-root <folder>]` is a coordinator and a launcher in one process, which starts each game server as a child process. `crates/server/src/run.rs` is its startup and the one place it chooses implementations:

- An `InProcessCoordinator` that knows the one place, with room for `--max-players` (50 by default) and `WhenEmpty::Keep` with `--keep-empty-servers`, signing tickets with a `TicketSigner` made at startup, wrapped in `Hearing` so it hears its servers' notices.
- A `GuestIdentity` beside it, its records a `SqliteUserRecords` in the save folder, `users.sqlite`.
- An `InProcessLauncher` whose `RunningServer` is a `child::ChildServer`: this same executable started as `place <place> --launched --listen <server-bind>:<port> --ticket-key <hex> --game-id --place-id --server-id --save <folder>`, with `--host` from `--server-host` and the `--server-script` files. It reads the server's standard output on a thread of its own and waits up to 60 seconds for its address; the server's standard error is the coordinator's. `exited` is the child's exit status: success is `Ok`, anything else, a kill among them, `Err`, which the launcher reports as `Exit::Failed`. Dropping it asks the server to stop and waits up to 10 seconds, then kills it.
- The port is 0, for one the system chooses, unless `--server-ports` gives a range, which is how the machine's firewall can be opened for the game servers. Then `ports::PortPool`, plain data, holds which ports of the range are given to a live server and which were found held by another program. `ports::start_on_a_port` gives a new server the lowest free port: it first binds a UDP socket there and closes it (`probe`); a port that is in use or refused is set aside and the next tried, as is one a child reports `taken`. A port set aside is tried after every other for 60 seconds, and still tried when it is all that is left. The server is held as an `OnPort`, whose `Lease` gives the port back when the launcher drops it, once it has been seen to exit; a closed UDP port binds again at once, on Windows and Linux alike. With no free port, or every free port held by another program, `start` is `LaunchError::Full`, which the player is shown as `the game is full for now: try again in a moment`; nothing else changes, and the next join after a server exits is answered. Without the flag, the default for development, nothing is pooled.
- The [API](#the-coordinators-api), served by `face::Face` on a thread of its own with a current-thread `tokio` runtime, and with `--web-root` the browser client's files beside it.

The main thread holds the coordinator and the identity role. Each request reaches it as an `Asked` on a channel, with a `tokio` oneshot for the answer: a client's frame goes to `placewright_login::wire::serve`, which may wait on the user records' file, here and not on the runtime. Between requests it polls the coordinator every 20 milliseconds, which takes in the servers' notices and has the launcher look at its children. A join that starts a server holds the requests behind it until the server says where it listens.

It writes one line on standard output, `coordinator <url>`, once it listens, and the rest on standard error, such as `started game server <id> (process <pid>) at <address>`, `game server <id> is now at <address>`, `user <id> given a ticket to game server <id>` and `user <id> left game server <id>`. [Hosting](hosting.md) is how to run it for players on other machines. Its save folder, `--save` or `PlaceWright/<place file name>` in the user's application data, holds the game's SQLite file, which every server it starts opens, the user records and the [game key](#the-game-key).

**Stopping.** Ctrl+C or a line `stop` on standard input stops it: the API stops taking requests and lets those under way finish, then each server is asked to stop and waited for, and each finishes its queued store writes as it stops. Its children are started in a process group of their own, so a Ctrl+C at the console reaches the coordinator alone, which stops them in order.

**Proposed:** the flags; `--listen` defaulting to `127.0.0.1:0` with the address written out; 50 players to a server; the 60-second start and 10-second stop limits; `--server-ports` written `<first>-<last>` or `N`, the lowest free port first, a port held elsewhere set aside for 60 seconds, and the words of a full game.

#### The launcher's control lines

A launcher and a server it started speak over the child's standard input and output, one line each. The child writes `address <address>` when it listens and again whenever that changes, with each new certificate, or `taken <address>` and exits when another program holds the address it was told to listen on; and `left <game> <server> <user>` for each `ServerNotice::Left`; nothing else goes on its standard output. The launcher waits for the first `address` and takes each later one as where the server is now. The launcher writes `stop`, and the child also stops when its input ends. A line the launcher does not know is warned of and skipped.

The pipes belong to the two processes, so nothing else can speak on them and no key is needed. An HTTP call back to the coordinator would have needed a secret for each child and a port open to the machine, and would not end the children of a launcher that dies. Across machines (M10) an agent will need a channel to its coordinator of its own; that is not built.

**Proposed:** the lines, and pipes over a call back to the coordinator.

### The coordinator's API

The coordinator speaks HTTP/1.1, served through `axum` 0.8. It serves HTTPS itself through `tokio-rustls` with the `ring` provider, TLS 1.3 only, from the [game key](#the-game-key) or from a certificate chain and key given as PEM files (`--certificate` and `--private-key`), such as a public authority's. With `--plain-http` it speaks plain HTTP for a proxy on the same machine that holds the certificate, and refuses to start on an address that is not the machine's own (`127.0.0.1`, `::1`) unless `--allow-plain-http-on-network` is given. Each TLS handshake runs on a task of its own and has 10 seconds to finish.

| Method and path | Body | Answer |
|---|---|---|
| `POST /v1/join` | A request of [the login wire](#identity), `application/octet-stream`: a challenge request or a join with its proof | 200 and the coordinator's answer frame, a refusal among them |
| `GET /v1/health` | | 200 `{"servers": [{"game": 0, "place": 0, "server": 1, "players": 1, "max_players": 50, "closing": false}]}` |

- Every path starts with its version. A body over 64 KiB is refused with 413, a path that is not there with 404, and a request while stopping with 503, each with a line of text.
- A refusal of the login or the join, another build's included, is in the answer frame, as words for the player.
- There is no leave: the game server tells the coordinator itself, over the [control lines](#the-launchers-control-lines).
- `health` tells how many users each server holds, not who; it is JSON, through `serde_json`, and a field one side does not know is ignored.

**The browser client's files.** With `--web-root <folder>`, a `GET` or `HEAD` of any other path is a file under that folder, `/` and a path ending in `/` its `index.html`, so the page and the API share one origin and the page needs no CORS. Each segment of the path must be a plain name (letters, digits, `-`, `_`, `.`, not starting with `.`), so nothing outside the folder can be named; a file that is not there is 404. It is sent with its type by extension, `application/wasm` among them so the browser compiles a module as it arrives, and `Cache-Control: no-cache`. A browser trusts the coordinator's HTTPS only with a public authority's certificate (`--certificate`), or over plain HTTP on `localhost` or `127.0.0.1` for development, which it counts as a secure origin; the game key's own certificate is for native clients. **Proposed:** `--web-root`, and serving the page from the coordinator.

**Pages from another origin. Proposed, not built.** If the page is served elsewhere, the API must answer CORS: `Access-Control-Allow-Origin` for the origins given by a flag, none by default, never `*`; methods `POST` for the join and `GET` for health; the header `content-type`, since `application/octet-stream` is not one a browser sends without asking first, so every join is preceded by a preflight `OPTIONS`, answered 204 with `Access-Control-Max-Age` of ten minutes. No credentials are involved: the guest's proof is in the body. Until it is built, a page served elsewhere cannot reach the API.

The client's end, in `placewright-http`, is no HTTP library: `HttpsClient` speaks one request to a connection over `rustls`, with `Connection: close`, and reads an answer sized by `Content-Length`, sent in chunks, or ended by the close, with at most 16 KiB of head and 1 MiB of body. A connect waits 5 seconds and an answer 60. It reads a coordinator address as `https://<host>[:<port>]`, or `http://` only for a host on this machine (`localhost` or a loopback address). A general client (`ureq`, `reqwest`) would bring dozens of crates and a root store for one fixed exchange, and would hide the certificate check the game key needs.

**Proposed:** the paths, the limits, the frames of the login wire as the join's body and JSON for health; a client of our own over a library.

#### The game key

Each game has a key pair, made once and kept. The client carries the public half and the server side the private half; at startup the coordinator makes a certificate from it, self-signed with the game key and holding it, and serves HTTPS with it.

- **The key** is an ECDSA P-256 key made with `rcgen` from the system's randomness. Its private half is kept as PKCS#8 in PEM, `game-key.pem`; its public half is its `SubjectPublicKeyInfo` as hex, `game-key.pub`. `GameKey::load_or_make(folder)` reads the key in a folder or makes one there, written so that two starts at once cannot keep two keys; a key file that does not read is an error, never replaced. Until the packager exists, `run` keeps it in its save folder, and the player is given the public half by `--game-key`, as hex or the file.
- **The check.** The client accepts a coordinator whose certificate holds exactly the game's public key, whatever name and dates the certificate carries, and checks the TLS 1.3 handshake's signature with that key, so only the holder of the private half can answer. A coordinator with another key is refused in words, `its certificate does not hold this game's key`. There is no mode that trusts anything else: an `https://` address with no game key is refused before anything is sent.
- A certificate given by files replaces the game key's, and a native client given that certificate's public key as its game key trusts it the same way. Checking a public authority's certificate against the system's roots is not built.

The mechanism and its alternative:

| Way | For | Against |
|---|---|---|
| The game key itself is the coordinator's key, pinned by the client (chosen) | Nothing to renew; works on any host name or address, with no name in the certificate; the same check as a game server's hash, with a key in place of a hash, so the certificate can be made anew at every start | The coordinator holds the game key itself; a leaked key needs a new one and both sides rebuilt, as decided |
| The game key as a private authority that signs a certificate for each coordinator | The game key could stay off the coordinator's machine; one key for many coordinators | The coordinator must know the names clients use, so a certificate needs every host name and address; it adds a chain check to what the client trusts |

**Proposed:** pinning the game key itself, ECDSA P-256, the file names, and the hex of the `SubjectPublicKeyInfo` as the public half's form.

### The tier check guard

`crates/player/tests/tier_guard.rs` holds [design rule 6](project-overview.md#design-rules) in the tests, which `scripts/check.sh` runs with `cargo nextest`. A role is what code is: a client, a game server. Code may know its role, since every tier has the same ones: a `GameServer` is the server, a client has `Players.LocalPlayer`, and `RunService:IsServer()` tells a script its side. A tier is which implementations stand behind the roles, and only startup may know it.

The test reads every manifest, build script and file under a crate's `src` and fails on any of these outside startup, naming the file, the line, the rule and what to do instead:

| Rule | Finds |
|---|---|
| `concrete-role` | A role implementation by name: `InProcessCoordinator`, `InProcessLauncher`, `MemoryDataStore`, `SqliteDataStore`, `LocalIdentity`, `GuestIdentity`, `MemoryUserRecords`, the `Loopback` types, and any name starting `InProcess`, `Loopback`, `Sqlite`, `Quic`, `WebTransport`, `Postgres` or `Redis` |
| `tier-name` | A name made of words that name a tier or a way of deploying, in any spelling: `tier`, `single player`, `multiplayer`, `dedicated`, `listen server`, `one machine`, `many machines`, `is platform`, `offline mode`, `host mode` and the like |
| `process-switch` | A bare yes or no about the process: `is_server`, `is_client`, `is_local`, `is_online` and the like. A predicate named for what it tests, as `is_server_source`, is fine |
| `downcast` | `downcast`, `downcast_ref`, `as_any`, `type_id` and their kin |
| `env-read` | Reading an environment variable through `std::env` |

Startup is `crates/player/src/roles.rs`, and `main`, `parse`, `Options` and `run` in the player's `main.rs`; for the [server executable](#the-server-executable), `crates/server/src/place.rs`, `crates/server/src/run.rs` and `main` in its `main.rs`; and for the [browser client](#the-browser-client), `start` in `crates/browser/src/lib.rs`. A rule may allow more, each with its reason: the crates that define the implementations (`roles`, `transport`, `store`, `quic`, `identity`, `http`) may name them, and names starting `Https` are role implementations too; `process-switch` allows `on_this_machine` in `crates/http/src/client.rs`, which asks whether a coordinator's address is a loopback one to decide whether plain HTTP may be spoken to it; `downcast` allows the place reader's value in `classdata/src/convert.rs`, a caught panic in `place/src/lib.rs`, a server thread's panic in `ended` in `crates/server/src/host.rs`, and `quinn`'s handshake data in `handshake` in the QUIC listener; `env-read` allows `save_folder` in the store, which finds the user's application data. Another test fails if an allowed file or item is gone.

It is a token scan, not a parser. Comments, doc text and string literals with a space are prose and are not read; a string with no space is a name (a flag, a feature, a `cfg` value, a variable's name) and is. Code only tests build is not read: `tests/`, and what `#[cfg(test)]` leaves out, with the files of its modules. It cannot see a check under a name it does not list, a value that carries the tier under an innocent name (a `bool` passed down from startup), names a macro builds, `#[path]` modules, Luau scripts, or a `cfg` on the target (`windows`, `wasm32`), which is a platform and not a tier.

## Client and server

A game server and a client each have their own `DataModel`, class data, Luau state, scheduler and physics world, in one process as in two. They share nothing: a `GameServer` is made from a tree, a `Listener` and a `Door`, a `Client` from a `Connection`, and whatever one knows of the other arrived as a message of bytes. `placewright-replication` holds the messages and both ends of them; the `server` module of `placewright-server` holds `GameServer`, and `placewright-client` holds `Client`, which the native player and the [browser client](#the-browser-client) both run. The simulation each side steps and the step counter, `Pace`, are in `placewright-simulation`, which both link; `placewright-server` re-exports them as its `simulation` and `pace` modules. The player runs the server on a [thread of its own](#the-players-wiring), which compiles only while the two share no tree and no runtime.

What is told to clients and the order of a frame follow Roblox and are decided; the messages themselves are **Proposed**, since the next slices add to them and reshape them. The server does not search its tree for changes: it reads the tree's [journal](#the-instance-tree).

### Which side does what

| | Game server | Client |
|---|---|---|
| Tree at the start | The place, loaded from its file, and the [default scripts](#the-default-scripts) | The root, the `Workspace` its runtime makes for the `workspace` global, and its own `Camera` in it |
| `Workspace.CurrentCamera` | The place's own, which no client is told of | Its own, made when the client is; nothing of it is sent |
| Scripts | Every `Script` that [starts with the place](#setting-a-property-from-a-script) | [Client scripts](#client-scripts-and-the-defaults), the default control, camera and animation scripts among them |
| Players and characters | Makes and destroys them, chooses the spawn, respawns | Receives them, and fires their signals on its copy |
| `Players.LocalPlayer` | Nil | The `Player` the server named |
| Characters it moves | Those that are no player's. A player's it [follows](#the-character-across-the-wire), and may move by [correction](#the-character-across-the-wire) | Its own player's, and no other. [Other players'](#other-players-characters) it draws where the server says they were |
| Physics | Its own world, which moves every unanchored part | Its own world, in which every unanchored part is [held where the server puts it](#loose-parts) |
| Health and death | Decides: `Health`, the fall below `FallenPartsDestroyHeight`, death | [Watches its copy](#health-and-death) |
| Animation | Plays on each player's character the tracks its client says play | Plays on its copy |
| Input, the camera, drawing | None | All of it |

This is as on Roblox, from its public documentation: a `Script` runs on the server and a `LocalScript` on the client, `LocalPlayer` is nil on the server, and a player's client simulates that player's character ([character ownership](project-overview.md#character-ownership)).

### The messages

A connection carries `ToClient` one way and `ToServer` the other, each a [frame](#the-frame). Every message is on the reliable channel but the two `Moved`, which go as datagrams while the character moves.

| Message | Kind | Channel | Holds |
|---|---|---|---|
| `ToClient::Changes` | 1 | Reliable | Whether it is the last of its list, and up to 1024 changes |
| `ToClient::LocalPlayer` | 2 | Reliable | The `Player` that is the client's own |
| `ToClient::Correct` | 3 | Reliable | A correction number, the root part of the client's character and the `CFrame` to put it at |
| `ToClient::Moved` | 4 | Unreliable; reliable at rest | Where [another player's character](#other-players-characters) is: a sequence number, the server's time, the root part, its `CFrame` and velocity, and whether it is at rest: 91 bytes as a frame |
| `ToClient::States` | 5 | Reliable | Another player's `Humanoid` and the states it entered, in order (at most 64) |
| `ToClient::Animation` | 6 | Reliable | Another player's `Animator` and its tracks, as `ToServer::Animation` holds them |
| `ToServer::Join` | 1 | Reliable | The client's [build id](#the-build-id), then the [ticket](#tickets)'s bytes, empty for none. Who is joining is what the ticket says. The build id is first and stays first |
| `ToServer::Moved` | 2 | Unreliable; reliable at rest | A sequence number, the last correction taken, the root part, its `CFrame` and velocity, and the `Humanoid`'s `MoveDirection`: 98 bytes as a frame |
| `ToServer::Humanoid` | 3 | Reliable | The `Humanoid`, the states it entered since the last, in order (at most 64), its `FloorMaterial` and whether it jumped |
| `ToServer::Animation` | 4 | Reliable | The `Animator` and, for each track that plays or fades out (at most 64): a key, the `AnimationId`, whether it plays and loops, its priority, time, speed, weight, the weight it fades to and how fast |

A change is one of:

| Change | Holds | The client |
|---|---|---|
| `Service` | A wire name and a class | Finds its service of that class, or makes it |
| `Create` | A wire name and a class | Makes an instance with no parent |
| `Set` | A wire name, a property and a value | Sets the property, whatever its tags. `Name` is a property here |
| `Parent` | Two wire names | Puts the first under the second |
| `Remove` | A wire name | Destroys the instance and everything under it |

- An instance crosses as a **wire name**, a `NetId`: a number the server gives out once and never again. An `InstanceId` never crosses. The client's `Mirror` keeps which of its instances stands for each name.
- A **value** is a tag byte and its fields, little-endian. Every variant of [`Value`](#values) has one. A reference to an instance the client was not told of crosses as a reference to none, and is [told again](#what-a-client-is-told) once the client has the instance.
- An **`Other`** crosses as its type name and bytes that the replication crate does not read. The host gives the sending end a coder and the receiving end its reverse; the player gives `placewright_classdata::wire`, which knows the `rbx_types` value inside. A value the coder turns down is not told, and the rest of the instance still is.

| `Other` | Types |
|---|---|
| Cross | `Attributes`, `Axes`, `BrickColor` (`TeamColor`), `Faces`, `MaterialColors`, `OptionalCFrame`, `Ray`, `Region3`, `Region3int16`, `SecurityCapabilities`, `Tags`, `UniqueId`, `Vector2int16`, `Vector3int16`; and, held undecoded because the class data does not know the property, `BinaryString`, `Bool`, `Enum`, `Float32`, `Float64`, `Int32`, `Int64`, `SharedString`, `String` |
| Do not cross | `Ref` held undecoded, which names an instance of the file it came from; `NetAssetRef`; `AssetContentMap`; and any other type held undecoded because the class data does not know the property: the vectors, colours, `CFrame`, `Content`, `ContentId`, `EnumItem`, `Font`, the ranges and sequences, `PhysicalProperties`, `Rect`, `UDim`, `UDim2` |

- A list of changes is cut into messages of at most 1024. The client applies none of a list until its last message has arrived, and then all of it before any script runs.

### What a client is told

`Replicator::attach(&mut DataModel)` turns the tree's [journal](#the-instance-tree) on. Once a turn the host calls `gather(&mut DataModel, views)`, which takes the journal and notes in each client's `ClientView` the instances that moved and the properties that were set, each once however often it changed; then `changes(&DataModel, &mut ClientView)` for each client, which turns that client's notes into changes by reading the tree as it is. So a change is told however it was made, with a signal or quietly, and one undone within the turn is not told. A view remembers, for each instance its client has, the wire name and the parent it was told; it does not remember values. A client that has been told nothing is given everything by a walk, once.

- **Told:** every service but `ServerScriptService` and `ServerStorage`, with everything under it and every property that is explicitly set, the hidden ones too. Roblox replicates neither of those two services.
- **Not told:** the `Source` of a `Script`, unless its `RunContext` is Client, because a client does not run it.
- **Not told:** a `Camera` that is a child of `Workspace`, anything under it, and `Workspace.CurrentCamera`. Each client has its own; Roblox's reference pages label the class and the property "Not Replicated". A `Camera` anywhere else, as in a `ViewportFrame`, is told.
- **Told to one client:** a `PlayerGui`, `PlayerScripts` or `Backpack` that is a child of a `Player`, and everything under it, go to that player's client alone. Roblox's reference pages label `PlayerGui` "Player Replicated" and `PlayerScripts` "Not Replicated". For `Backpack` they show it reached from a server script and from its owner's client and say nothing of other clients, so it is kept from them as the other two are.
- **Not told:** what the host's skip test names, and everything under it. The player's server gives `defaults::is_default`, so no [default script](#the-default-scripts) crosses.
- **Not told to its owner:** the `CFrame` and `AssemblyLinearVelocity` of a part under the character of the client's own player, once the part has been made, while its `Humanoid` is not dead. That client moves it; a move the server makes reaches it as a [correction](#the-character-across-the-wire). Once it is dead, the parts its broken joints let go are the server's and are told.
- **Not told:** a joint's `Transform`. Each side poses its joints from the tracks it plays.
- **Not told as changes:** the `CFrame` and `AssemblyLinearVelocity` of any part of a player's living character once the part has been made, and its `Humanoid`'s `State`. Each other client is sent them as [a stream](#other-players-characters) instead.

An instance that comes into what a client is told of is made there with all it holds, as at joining; one that leaves it is removed there. That covers a move to or from `ServerStorage`, into or out of another player's `Backpack`, and a destruction.

The changes of one call are in this order:

1. Every new instance is made.
2. The new instances get their properties.
3. New instances go under their new parents, so a new subtree is whole before it is attached, in whatever order the server built it.
4. New subtrees go under parents the client already has, and instances that moved are moved.
5. Instances the client already has get their changed properties.
6. Instances that are gone are removed: one `Remove` for the top of each subtree that left.

So when a client hears that its `Player.Character` changed, the new character is whole and in `Workspace`, and the old one is still there. Roblox promises less: there an instance can arrive before its children, which is why its client scripts wait with `WaitForChild`.

**References.** A property that refers to an instance the client lacks is told as a reference to none, and the view notes it. When the client is given that instance, the property is told again in the same list, though nothing set it.

### What a client fires

The signals of players are not part of the tree, so the client fires them as it applies changes, through `placewright_players::remote`:

- A `Player` arriving under `Players` fires `PlayerAdded(player)`; one about to be removed fires `PlayerRemoving(player)`.
- A `Player` whose `Character` changed fires `CharacterRemoving(old)` if it had one that still exists, then `CharacterAdded(new)` and `CharacterAppearanceLoaded(new)`. For a `Player` that arrived in the same list these fire after the resumption point that runs the listeners of `PlayerAdded`, so a listener that connects to `CharacterAdded` there hears of the first character, as on Roblox.
- `ToClient::LocalPlayer` sets `Players.LocalPlayer`.

Every other signal is the tree's own: applying a change queues `ChildAdded`, `Changed` and the rest as any change does. Once everything that arrived is applied, `Runtime::deliver()` runs one resumption point.

### What a client's word may change

A client's own changes to its copy stay on the client, as on Roblox. What it says of its own character is taken, each part checked by the `ClientView` of its connection; see [the character across the wire](#the-character-across-the-wire). A word about anything else is dropped. What a client said is not told back to it; any other client is told it.

### The character across the wire

The client simulates its own character and tells the server the result; the server spawns, respawns and judges death, as in [character ownership](project-overview.md#character-ownership). This is Roblox's network ownership of a player's character, whose owning client's moves, and the animations it plays through the `Animator`, reach the server and the other clients.

**What the client says**, once a frame after its steps (`Client::send`):

- `Moved` each frame the root part's `CFrame`, its velocity or the `MoveDirection` changed, as a datagram with a sequence number one above the last. The first frame nothing changed, the same movement goes once more on the reliable channel, so the place it came to rest cannot be lost. A movement too large for `max_datagram_size()` goes reliably.
- `Humanoid` when the `Humanoid` entered a state or its `FloorMaterial` changed: every state the controller entered since the last, in order, so the server passes through the one-step `Jumping` however many steps a frame ran. `Dead` is never said. It jumped if `Jumping` is among them.
- `Animation` when a track of the character's `Animator` starts, stops, changes speed or loop or priority, or begins a fade: the whole list of tracks that play or fade out. Time passing alone is not told; each side moves its tracks on by itself.
- Nothing while its `Humanoid` is dead.

**What the server takes** (`ClientView`):

- `Moved`, only for the root part of that client's own living character. One whose sequence number is not above the last one heard, or whose correction is not the last one sent, is dropped as stale. One with a number that is not finite, or that went farther than the [limits](#the-limits-of-a-movement) allow, is refused. Otherwise the root part's `CFrame` and `AssemblyLinearVelocity` are written quietly, as a simulation's move is, and the server's own [placing of jointed parts](#joints) puts the rest round it. `MoveDirection` is set, and its `Changed` fires.
- `Humanoid`, only for that character's `Humanoid` while it lives: `FloorMaterial` and `Jump` are set, firing `Changed`, then each state in turn. `Dead`, and anything once the server's `Humanoid` is dead, are skipped: death is the server's word. `placewright_character::Follower` fires for each change what the controller fires: `Jumping` or `FreeFalling` for the state left, `StateChanged`, then the signal of the state entered, and `Running(speed)` on entering `Running` and, from the velocity of each `Moved`, by the controller's rule. `Died` and `HealthChanged` are the server's own.
- `Animation`, only for an `Animator` in that character. `Runtime::mirror_tracks` loads a track for each key not seen before, from the clip its `AnimationId` names, and puts every mirrored track in the state told: playing, time, speed, weight and fade, loop and priority. A track no longer told fades out. `Stopped` fires when a track stops; `Ended`, `DidLoop` and the pose follow from the server's own step, so its parts are posed as the client's are, a frame behind. `Runtime::animator_tracks` is the client's side of it.

**Corrections.** After each turn's changes the server looks at the root part of each client's living character. If it is not where that client last put it, a server script moved it; if a movement was refused since the last look, the client is wrong. Either way the server sends `Correct` with the next correction number and the `CFrame` the server has. The client sets its root part there as a script would, so its controller moves the body and keeps its velocity, and names that number in every movement after. What it said before is stale, so a server-set `CFrame` teleports the character, as on Roblox. **Who wins in one turn:** the server takes what arrived first and runs its steps after, so a server script that sets the `CFrame` in the same turn wins. A correction keeps the character's velocity, as a script's move does on the client.

Every other property a server script sets on a player's character, `WalkSpeed`, `JumpPower`, `Health` and the rest, crosses as any change does, and the client's controller reads it the next step.

#### The limits of a movement

`MovementLimits` is data; `MovementLimits::default()` gives these. The numbers are chosen to catch the impossible, such as a teleport the server did not make, and never a real player. Anti-cheat beyond this is the developer's own server scripts, as on Roblox.

| Limit | Default | Means |
|---|---|---|
| `walk_factor`, `walk_slack` | 2, 10 | Over the ground, `WalkSpeed` times 2 plus 10 studs a second |
| `rise_factor`, `rise_slack` | 1.5, 10 | Up, the speed of a jump times 1.5 plus 10: `JumpPower`, or with `UseJumpPower` false the speed that rises `JumpHeight` |
| `fall_seconds` | 3 | Down, what `Workspace.Gravity` gives after 3 seconds: 589 studs a second |
| `most_elapsed`, `time_slack` | 1, 0.25 | The speeds are allowed for the seconds since the last movement taken, at most 1, plus 0.25. The first movement is allowed the full second |
| `distance_slack` | 4 | Studs allowed in every direction on top |

A refused movement is not taken, and the client is corrected when the server next tells it.

#### Loose parts

The server is the authority for every unanchored part that is no living character's, and the client follows. The client's physics world holds each as a fixed box where the tree puts it (`Physics::follow_unanchored`): it is moved when its `CFrame` arrives, never written back and never destroyed for falling. The server's world moves them, and their `CFrame`s cross as changes each turn they move. That costs about 70 bytes a moving part each server turn, on the reliable channel; the client sees a part where the server had it at its last turn; and a character cannot push a loose part on either side, since the client's part does not move for it and the server holds a player's character as a fixed capsule.

### Other players' characters

Each client sees the other players' characters move as their own clients moved them: the server passes on what it took, and each client draws it a little in the past. A client never simulates another player's character. This follows Roblox, whose clients see other players' characters move from what their owners simulate, and whose animations reach every client through the `Animator`.

**What the server sends.** After each turn's changes, `Replicator::remote` gives each client, for every living player's character but its own player's:

- `Moved` with a sequence number one above the last it sent that client for that character, each turn the root part's `CFrame` or velocity changed, as a datagram. The server's time of the turn goes with it. The first a client hears of a character, and once it has not moved for `REST_AFTER` (0.25 seconds), the same movement goes on the reliable channel marked at rest, so the place it stopped cannot be lost. **Proposed:** `REST_AFTER`, our choice: a turn in which the owner's datagram was lost must not look like a stop.
- `States` with each state the `Humanoid` entered, in order, as its owner said them, and with a state the server set itself. `Dead` is not sent: death crosses as the `Health` and the broken joints, as any change does.
- `Animation` with the whole list of tracks, each time the owner's list changed and once when the client first sees the character.

A dead character leaves the stream, and its parts cross as changes again, as [loose parts](#loose-parts) do. A respawned one joins it when it arrives. On the Baseplate in release, one client is sent 60 datagrams and 5,460 bytes a second for each other character that walks, and almost nothing reliable.

**What the client does.** `placewright_replication::Interpolator` keeps each character's movements, at most `BUFFER_SECONDS` (1 second) of them, in the order of the server's time. A repeated one is dropped, a late one goes into its place, and a lost one leaves a longer gap to cross. Each frame the client draws the root part where the server had it `INTERPOLATION_DELAY` (0.1 seconds) before the newest it has heard, blending the two movements on either side: position in a straight line, turn by the shortest arc, velocity in a straight line. Past the newest it carries on at that velocity for at most `MOST_EXTRAPOLATION` (0.1 seconds), then holds still; at rest it is exactly where the server has it. The root part's `CFrame` and `AssemblyLinearVelocity` are written quietly, and the client's own placing of jointed parts puts the rest round it. The `States` are set and `Follower` fires the same signals the server fires for its own copy, `Running` included from the drawn velocity; the `Animation` is played by `Runtime::mirror_tracks` on the client's copy of the `Animator`. **Proposed:** the three times, our choice. Roblox does not publish how far behind it draws other players' characters.

**Solid.** On each side the controller holds every living character it does not move as a fixed capsule of its own shape where the root part is, moved there each step. So a client's own character stands against another player's and walks round it, and is never pushed by it; the server does the same for every player's character. Two characters that walk into each other each stop against where the other was, a little in the past, as on Roblox. Nothing pushes a character another side moves.

### Joining a server

1. The client connects and sends `Join` with its build id and the ticket the coordinator answered its join with.
2. A build id that is not the server's closes the connection with `BUILD_MISMATCH` and the [words for the player](#the-build-id). So does a first message the server cannot read, as a `Join` of an older layout, or a frame of another protocol version: a client of the same build never sends one. After a client has joined, a message that does not read is dropped, as before.
3. The server's `Door` holds its `TicketGate`. A ticket it refuses closes the connection with the refusal's code and a reason the player can read. A good one gives the seat: the user id, `Name` and `DisplayName` the coordinator signed.
4. The server [adds the player](#joining), which spawns its character, and [gives it](#the-starter-containers) the settings of `StarterPlayer` and the starter scripts.
5. The server sends that client everything it is told, the new `Player` and character included, and then `LocalPlayer`. The clients already there hear of the new player in the same turn.
6. The client applies it, sets `Players.LocalPlayer` and [starts its scripts](#starting-a-client).

The player reads its connection until `LocalPlayer` has arrived, and fails if it has not after 600 tries 5 milliseconds apart. A connection the server closes before that fails the run with `the game server refused the join:`, the reason and the code; one closed later, with `the game server closed the connection`. A close with `BUILD_MISMATCH` fails it with the reason alone, the same words the coordinator gives.

| Close code | Name in `placewright_replication::close` | Why |
|---|---|---|
| 0 | | A normal close |
| 1 | `JOIN_FAILED` | The ticket was good but the player could not be added |
| 2 | `TICKET_MISSING` | The join carried no ticket |
| 3 | `TICKET_MALFORMED` | The ticket cannot be read |
| 4 | `TICKET_ALTERED` | Its signature does not match: it was changed, or another key made it |
| 5 | `TICKET_EXPIRED` | Its time is up |
| 6 | `TICKET_ELSEWHERE` | It is for another game, place or server |
| 7 | `TICKET_USED` | It has already admitted a connection |
| 8 | `BUILD_MISMATCH` | The client is of another build, or its join could not be read |

### Leaving

When a client's connection closes, its server removes that player and, if a ticket had let it in, tells the coordinator through its `Door` that the user has left. A connection its transport reports closed because the peer stopped answering is the same. The other clients are told the `Player` and its character are gone, and fire `PlayerRemoving`; the server plays on for whoever remains. The coordinator frees the seat and, as on Roblox, has the launcher stop a server that is now empty; the launcher's next look sees the thread end and reports it.

When the window closes, the player drops the client, which closes its connection, and polls the coordinator, 5 milliseconds apart and at most 600 times, until the coordinator has heard that the user left and the server it was alone in has stopped and been reported. Then it drops the roles. A coordinator that has not heard by then fails the run with `the game server did not hear the player leave`.

### One frame of both sides

The server's turn is on its own thread, as the [wiring](#the-players-wiring) gives it. A frame of the client:

1. The client takes what arrived and applies it, with a resumption point.
2. The client runs its steps that are due.
3. The client [says what its character did](#the-character-across-the-wire).
4. The client's [render step](#one-frame), and the picture.

Each side counts its own steps from the real clock. What either side sends reaches the other at its next turn or frame.

### What is left for the next slices

Nothing of the game is shared: the two sides are on different threads and have no `Rc` in common. What the process shares is its wiring, the channel that carries the server's word to the coordinator, and standard output.

What is left, for the next slices of [M5](roadmap.md#m5-all-roles-in-process-l) and after:

1. **A respawned character on its own client starts about 5 studs high** and drops, after a death by `Health`. The others see it come down.
2. **The server knows only the clips it was given.** The developer's own clips beside a place and from `--animation` are given to the client alone, so the server plays the bundled clip under the same id, or an empty track.
3. **No prediction or ownership of loose parts near a player,** which Roblox gives the nearest client. A character cannot push a loose part on either side, and a part the server moves is seen a turn late.
4. **`Humanoid:MoveTo` and `Sit` do nothing,** on either side; see the [gaps](#known-gaps).
5. **A reference to an instance that left and came back** points, on the client, at the copy that was removed until the property is set again. Only a reference told as none is told again by itself.
6. **Only the movement is a datagram.** Changes, loose parts included, are all reliable.
7. **No remote events or functions,** and no `Instance` a client makes reaches the server.
8. **Nothing times out at the door.** A seat the coordinator gave for a ticket that is never used stays taken, and a connection that never sends `Join` stays open.
9. **A gap in the stream is crossed at once.** When no datagram arrives for longer than the delay and the extrapolation together, another player's character holds still and then catches up in a step or two: about a stud, with three in ten lost.
10. **The server does not cull.** Every client is sent every other character, however far.

## To verify

1. What `SignalBehavior.Default` means today. The design treats it as Deferred. A script cannot read the property, so this needs public documentation or a play-test.
2. Whether "Attempt to set `X` as its own parent" shows the full name or the name alone. The design shows the full name; the measurement used an instance with no parent, where the two are the same.
3. `Stepped` receiving the time and the step length. Public documentation says so; it could not be measured in edit mode.
4. What happens to the task that would be the 81st in a chain of deferred tasks. The design keeps it for the next resumption point.
5. The re-entrancy error for a signal: whether the class named is the instance's or the one that declares the signal, what a signal from `GetPropertyChangedSignal` is called (the design writes `TransparencyChanged`), and whether the script is named in full or by its `Name`.
6. Whether a thread that waits on a signal (`Wait`, `WaitForChild`) is still resumed by an event dropped at the re-entrancy limit. The design resumes it.
7. What a number property does with a value that is not a number, a string, a boolean or nil, such as a table. The design raises the wrong-type error.
8. Whether an instance property other than `Parent` raises the `invalid argument #3` error for a wrong value. The design raises the wrong-type error.
9. What an enum property does with an item of another enum, and with a number that is not whole. The design raises for both.
10. How a float shows in `tostring` of a `Vector3` and the other value types when it is not exact, such as 0.1. The design prints the shortest text that reads back as the same 32-bit float.
11. The error for a missing argument of `Connect`, and for an argument of the wrong type to a method.
12. Whether a thread shares the script timeout of the thread that started or resumed it.
13. Physics against Studio: how far a dropped part bounces and how soon it rests, whether an anchored part below `FallenPartsDestroyHeight` is left alone (the design leaves it), and whether the height is compared with a part's centre.
14. The capsule's surface and bounce, and the 0.28 m stud as the physics length unit. All three are choices, not measurements.
15. Which way up an image lies on each face, and whether a face mirrors it. The design is in [the frame](#the-frame); public documentation does not say.
16. Where the first tile of a `Texture` starts and which way `OffsetStudsU` and `OffsetStudsV` move it. The design starts at the face's top left corner and moves the tiles left and up. The Baseplate cannot tell: its face is a whole number of tiles from any corner or from the middle.
17. How a tint and a transparency blend a `Decal` over its part. The design multiplies the image's colour by `Color3` and its alpha by one less `Transparency`, and mixes it with the part's colour as sRGB numbers. The mixing is fitted to the Baseplate's ground alone.
18. Whether a `Decal` still shows on a part whose `Transparency` is 1. The design shows it.
19. Whether a key held when the window loses focus gets an `InputEnded`, in what order, and with which `UserInputState`. Public documentation says only that input events do not fire without focus. The design ends each with `End`, before `WindowFocusReleased`.
20. Whether one `InputObject` is reused for every press of a key. Public documentation says an object is made when an input begins and lasts until it ends. The design keeps one for each key, button, the movement and the wheel.
21. `GetMouseDelta()` while the mouse is free. Its own documentation says zero; the documentation of `MouseBehavior` says it is the same locked or free. The design gives zero.
22. The order of `PreRender`, `RenderStepped` and the functions bound to the render step, and whether deferred signals are flushed between input events. The design runs the bound functions, then `PreRender`, then `RenderStepped`, and has a resumption point after each event.
23. What binding a name twice with `BindToRenderStep` does. Studio raises nothing; the design replaces the first function.
24. `JumpRequest`. Public documentation says it fires several times for one request and not at all without a character. The design fires it once for each press of Space.
25. The `Position` of a keyboard `InputObject`, and the `Delta` of a mouse button's. The design gives zero for both.
26. How far `CFrame.lookAt` may be from straight up or down before the X axis is taken as up, and what it does when `up` is given and runs along the look. The design switches only when the two are parallel, for any `up`.
27. The text of an error for a wrong argument to a value method such as `CFrame:Lerp`. Studio writes `Unable to cast double to CoordinateFrame`; the design writes `invalid argument #2 to 'Lerp' (CFrame expected, got number)`.
28. Whether `Humanoid:Move` with `relativeToCamera` follows the camera as it turns afterwards. The design turns the direction once, when the call is made; the control script calls it every frame.
29. The order of `Jumping`, `FreeFalling` and `StateChanged` for one change, whether `Jumping(false)` fires at all, and how long `Jumping` lasts. The design fires the signal of the state left, `StateChanged`, then the signal of the state entered, and leaves `Jumping` after one step.
30. When `Running` fires and with which speed. The design tells the measured speed over the ground when it changes by more than 0.1.
31. Whether `MoveDirection`, `FloorMaterial` and `Jump` fire `Changed` when the engine changes them. The design fires them.
32. What `Humanoid.Jump` set in the air does, and how soon it reads false again. The design drops it in the next step.
33. `ChangeState(Jumping)` in the air, and `ChangeState` to a state such as `Physics` or `Seated`. The design jumps for the first and only holds the others until the next step.
34. The states a new character passes through. The design goes from `None` to `Freefall` or `Running` in its first step.
35. The state of a character sliding down a floor steeper than `MaxSlopeAngle`. The design says `Freefall`.
36. Whether a `Move` direction shorter than 1 walks slower, and whether its vertical part is ignored. The design does both.
37. The character's acceleration, its control in the air, how fast it turns and how it settles at its standing height. All are choices; see [movement](#movement).
38. What collides for a character. Roblox collides its parts; the design has one capsule of radius 1 and height 3 about the root part.
39. `CanCollide` and `Transparency` of the root part of a character. The design leaves `CanCollide` at its default and sets `Transparency` to 1.
40. What a track that does not loop does at its end. The design holds its last pose, stops it and fades it out over 0.1 seconds.
41. Whether a stopped track goes on through its clip while it fades out, and whether `DidLoop` fires then. The design moves it on and does not fire.
42. How tracks of different priorities mix when the higher one's weight is under one, and what weights that add up to more than one do. The design is in [playback](#playback).
43. What `Play` does to a track that is already playing. The design keeps its time and only fades its weight and sets its speed.
44. `LoadAnimation` for an `AnimationId` that names nothing loadable. The design warns and gives an empty track.
45. Which properties of an `AnimationTrack` fire `Changed`. The design writes `TimePosition` quietly and announces the others.
46. Where a deferred listener of `Stepped` runs. Roblox's documentation has a script write `Motor6D.Transform` in `Stepped` to pose a joint over an animation, which needs the listener to run before the parts are placed. The design runs deferred listeners at the end of the step, after the simulation and the placing.
47. Which part is the root of an assembly. Roblox chooses by rules of its own; the design takes the part that joints hang from and no joint holds.
48. `CanCollide` and `Massless` on the parts of a default character. The design sets `CanCollide` false on all and `Massless` true on all but the root.
49. Every lighting constant and the tone curve. They are fitted to Studio's picture of the Baseplate at three times of day with its own `Lighting` values, so how the picture follows `Brightness`, `ExposureCompensation`, `EnvironmentDiffuseScale`, `EnvironmentSpecularScale` and `ShadowSoftness` at other values is a guess. The two environment scales are not used.
50. How `Ambient` and `OutdoorAmbient` combine. The Baseplate has them equal; the design takes the larger everywhere, indoors or out.
51. How `ColorShift_Top` tints the light. The design multiplies the light by one plus it. `ColorShift_Bottom` is not used.
52. How the light and the sky change as the sun rises and sets, and how strong moonlight and its shadows are. The design is fitted at 06:30 and midnight only.
53. How `Atmosphere` thins the view. The design is a plain exponential in `Density`, fitted to the Baseplate's ground towards the horizon.
54. Which way round the six `Sky` images lie. The design is in [light, shadow and sky](#light-shadow-and-sky); the Baseplate's sky is the same all the way round and cannot tell.
55. How the sun and moon images are blended with the sky. The design adds them, so black adds nothing.
56. When `CharacterAdded` fires. Public documentation says both that it fires before the character is parented to `Workspace` and, for `LoadCharacterAsync`, that `Character` is set, `CharacterAdded` fires and then `Changed` fires. The design parents the character, sets `Character`, which queues `Changed`, and then fires `CharacterAdded`.
57. When `CharacterAppearanceLoaded` fires for a character with nothing to load. The design fires it right after `CharacterAdded`.
58. Where a character stands on a `SpawnLocation`. Public documentation says players spawn above it, at different points on its top. The design puts the root part where it stands, over the middle.
59. Where a character spawns in a place with no usable `SpawnLocation`. The design uses the origin.
60. Whether `Player.RespawnLocation` must be enabled, and what a neutral player does with a team's spawn. The design does not ask `Enabled` of it, and opens a team's spawn only to a player of that team.
61. Whether `StarterPlayer`'s walk and jump settings apply over a `StarterHumanoid` or a `StarterCharacter`. The design leaves both as the place made them.
62. Whether `LoadCharacter` empties a `PlayerGui` whose contents ask to be kept (`ResetOnSpawn` false). The design empties it.
63. When `Died` and `HealthChanged` fire after a script sets `Health`. The design looks once a step, after the simulation, so they fire in the step that follows the change; a `Health` set and set back within one step is not noticed.
64. The order of `HealthChanged`, `Died` and `StateChanged` at a death. The design fires `HealthChanged`, then `Died`, and `StateChanged` in the next step.
65. What `Health` and the `Humanoid` do when a character falls below `FallenPartsDestroyHeight`, and whether its parts go one at a time. The design destroys every part in one step, sets `Health` to 0 and fires `Died`.
66. What the parts of a dead character do. Public documentation says body parts collide in the `Dead` state as the avatar settings decide. The design makes every part but the root collide and tips each a little.
67. Whether a character that a script destroys, or whose `Humanoid` is removed, is respawned. The design respawns only after the `Humanoid` has died.
68. Whether `RespawnTime` is read at the death or when it is up. The design reads it at the death.
69. What `Humanoid:TakeDamage` does to a dead `Humanoid`, and its errors for a wrong argument. The design does nothing to the dead.
70. Where a `Script` whose `RunContext` is Client runs. Public documentation lets it run in more places than a `LocalScript`, such as `Workspace` and `ReplicatedStorage`. The design runs it only where a `LocalScript` runs.
71. Whether a client script is stopped when it is destroyed, disabled or moved out of its container, and whether enabling one starts it. The design starts a script once and never stops it.
72. When the scripts of `StarterCharacterScripts` reach a character. The design copies them when `CharacterAdded` is delivered, with the character already in `Workspace`, ahead of every listener that connected after the player joined.
73. What `StarterPlayer.CreateDefaultPlayerModule` false does. The design leaves out the default control and camera scripts.
74. Whether a place's `PlayerModule` or `Animate` replaces the default by its name alone. The design asks only the name, whatever the class.
75. Which `StarterPlayer` properties a `Player` takes on joining. The design copies the seven in [the starter containers](#the-starter-containers).
76. The default keys other than W, A, S, D and Space: the up and down arrows walking, the left and right arrows turning the camera, I and O zooming, Shift for mouse lock. They are as public help pages describe the default controls, and were not measured.
77. Every number of the default camera, and whether it follows its subject rigidly. The design trails a moving subject a little; see [the camera script](#the-camera-script).
78. Whether the camera turns back behind a respawned character. The design keeps its direction.
79. The `CameraType` of the camera a player gets. The place file's camera says `Fixed`; the design's camera script sets `Custom` once when it starts.
80. Who turns the character with the camera in first person and under mouse lock. The design's camera script does, through `AutoRotate` and the root part's `CFrame`.
81. How much of a first-person character is hidden, and from what distance a near camera hides it. The design hides every part, in first person and under 1.5 studs.
82. How the camera keeps clear of what is behind it. The design casts one ray and stands 0.7 studs off the surface it hits.
83. What `Workspace:Raycast` gives for a ray that starts inside a part, and its errors for wrong arguments. The design reports the part at distance 0.
84. Where a material's pattern starts on a part, and whether it turns with the part's faces as ours does. The design measures it from the block's centre along the block's own axes.
85. How each material looks in other light and from other distances. The tints and patterns were fitted to one mid grey block of each, 4 studs a side, at 14:30 from about 10 studs; a coloured part, night and a far view were not compared.
86. The corner studs are counted from on the faces other than the top and the front, and which squares of a `Universal` face are bosses. The design counts from the bottom left seen from outside, and puts a hollow in the first square.
87. Whether a `ForceField` or a `Glass` part casts a shadow, and what `Transparency` does to a `ForceField`. In the design a force field casts none, glass casts one only when its `Transparency` is 0, and `Transparency` fades a force field further.
88. The curves of animation easing. The design takes `TweenService`'s cubic, elastic (a period of 0.3) and bounce curves, with a pose's `In` as their out and its `Out` as their in, for `Cubic` and `CubicV2` alike, although the reference calls `Cubic` reversed between the editor and play. A `Constant` pose holds whatever its direction, where the reference says the direction picks the keyframe it snaps to. Every pose in the default animations is `Linear`, so none of this could be checked against them.
89. What a `Pose.Weight` between 0 and 1 does. The design treats any weight above 0 as a full key; Studio saves only 0 and 1 in the default animations.
90. Whether `KeyframeReached` fires for a named keyframe at time 0 when a track starts. The design fires it only when a track wraps round to it.
91. Whether an animation authored for one `HipHeight` is changed on a character of another, as `KeyframeSequence.AuthoredHipHeight` suggests. The design plays it as it is.
92. The error `Player:LoadCharacter` raises on a client. The design raises `LoadCharacter failed: a character can only be loaded by the game server`.
93. Which side destroys a player's character that fell below `FallenPartsDestroyHeight`, and when `Died` fires on the client for it. In the design the server does, from where the client says the character is, and the client's `Died` follows a frame later.
94. Whether `PlayerAdded` fires on a client for its own player. In the design it fires before any client script has started, so none hears it.

## Known gaps

These are not built. Each is needed by the milestone named.

1. **No `BrickColor` value.** `SpawnLocation.TeamColor` loads as an opaque value.
2. **Hostile place files.** `rbx-dom`'s binary reader panics on some malformed input and sizes allocations from the file's own counts. The loader checks the framing first and catches panics, so truncated and corrupted copies of the Baseplate return errors, but a crafted file can still abort the process. Acceptable while the packager reads only the developer's own files.
3. **`WaitForChild` in immediate mode** misses a child that is renamed to the awaited name after it was parented.
4. **The script API's methods and events are listed by hand.** They move to the public API dump when the script API widens (rung 2).
5. **Every part is a box.** Balls, cylinders, wedges, meshes and `Terrain` are not shaped; `Terrain` has no body at all.
6. **No joints or assemblies.** Welds and other constraints are ignored, so unanchored parts that are joined fall apart. `Massless`, collision groups, `CanQuery`, `CanTouch`, `Touched` and the `AssemblyLinearVelocity` family are not built.
7. **Only `CustomPhysicalProperties` sets a part's surface.** The per-material table, `MaterialVariant`s and the friction and elasticity weights are not read.
8. **The sync walks every instance under `Workspace` each step.** It moves to change signals when place size makes that cost matter.
9. **Every part is drawn as a box**, but for the two shapes a `SpecialMesh` gives: a head and a bevelled block. `Shape`, wedges, other meshes and `Reflectance` are not read. A material's pattern and a finish lie on a head or a bevel as on the nearest face of its box. Materials are our own patterns, not Studio's images, so each is like Studio's in kind and colour and not in detail. Glass does not bend or hide what is behind it, a force field has no moving pattern, neon has no glow round it, and metal mirrors only the sky's light, not the scene. `MaterialVariant`s and `MaterialService` overrides are not read. The pins Studio shows on `Hinge`, `Motor` and `SteppingMotor` faces are not drawn.
10. **See-through blocks are sorted by their centres,** so two that cross, or a large one round a small one, can blend in the wrong order.
11. **No image is loaded from anywhere.** The renderer draws only the [placeholders](#placeholder-images) and the [default character's images](#the-default-characters-images); a surface naming any other image is not drawn.
12. **The whole scene is re-read every frame,** and nothing is culled. It moves to change signals when place size makes that cost matter.
13. **`gameProcessedEvent` is always false,** and no input is kept from scripts: there is no interface, text box or menu to take it first.
14. **Only the keyboard and the mouse.** No touch, gamepad or text input, no `ContextActionService` or input actions, no `Mouse` object, no `GetLastInputType`, and `InputObject:IsModifierKeyDown` is missing.
15. **The camera is only its properties.** No `ScreenPointToRay`, `ViewportPointToRay` or `WorldToScreenPoint`, no `Workspace.CurrentCamera` that replaces itself when destroyed, and `CameraType` and `CameraSubject` do nothing by themselves: the camera script reads them.
16. **A client script starts once and is never stopped:** not when it is destroyed, disabled or moved out of its container, and enabling a disabled one does not start it. The headless command runs none. `RenderStepped` can be connected from any script. A server `Script` that arrives in `Workspace` after the place has started does not start either.
17. **The default controls are the keyboard only.** `DevComputerMovementMode` is read only for `Scriptable`: there is no click to move, no touch and no gamepad, and no module for a place's scripts to ask for the controls or the camera.
18. **Value arithmetic is partial.** `CFrame:ToAxisAngle`, `Orthonormalize`, `AngleBetween`, `fromRotationBetweenVectors`, `fromEulerAngles` and `ToEulerAngles` with a rotation order, the lower-case older names, `Vector3:Abs`, `Ceil`, `Floor` and `Sign`, and most of `Vector2`'s methods are missing. Trigonometry is 64-bit where Studio's is 32-bit, so a result can differ in its last digits.
19. **A `Humanoid` only walks, jumps and falls.** `MoveTo`, `WalkToPoint` and `WalkToPart`, `SetStateEnabled`, sitting, platform standing, climbing and swimming are not built, and `Humanoid.RootPart` reads nil.
20. **A character is one capsule.** Its rig's parts collide with nothing. It does not press on what it stands on, is not carried by a floor that moves, and its velocity can be read, as the root part's `AssemblyLinearVelocity`, but not set by a script.
21. **A floor steeper than about 75 degrees holds no character,** whatever `MaxSlopeAngle` says, and neither does a gap narrower than the capsule that lies under its middle: the character drops until the capsule itself rests on the sides.
23. **The controller walks every instance under `Workspace` each step** to find the characters, as the physics sync does for parts.
24. **A hidden character casts no shadow,** because no see-through block does.
25. **Only `Motor6D` joins parts.** `Weld`, `WeldConstraint`, `AnimationConstraint` and every other joint and constraint are ignored, and a joined part has no mass and no collision of its own.
26. **The animation API is partial.** No `Humanoid:LoadAnimation`, no markers or keyframe signals (`GetMarkerReachedSignal`, `KeyframeReached`, `GetTimeOfKeyframe`), no `Animator.AnimationPlayed`, no `RunService.PreAnimation`. A track is kept for as long as its `Animator` lives.
27. **Clips come only from our own text format.** A `KeyframeSequence` or a curve animation in a place, and an `rbxassetid://` animation, are not read.
28. **The default animation script knows four clips.** No climbing, swimming, sitting, tools or emotes, no blend between a walk and a run, and none of the values a place sets to change the default animations. `PlaceWrightDev.DefaultRig()` is temporary.
29. **Joints are found by walking every instance under `Workspace` each step,** and each `Animator` walks its rig. Both move to change signals when place size makes that cost matter.
30. **The default rig is simple shapes.** No hair, no attachments, no accessories, and its look has been judged from still pictures only. A dead character's head and bevelled parts collide as their boxes, and the head and hair of a tall character stand above the controller's capsule.
31. **No post effects.** `BloomEffect`, `SunRaysEffect`, `DepthOfFieldEffect` and the other effects under `Lighting` are not drawn. The Baseplate has the first three; the sun has no glow or rays.
32. **Part of `Lighting` is not read.** The older fog (`FogColor`, `FogStart`, `FogEnd`), `ColorShift_Bottom`, the two environment scales, `Sky.SkyboxOrientation`, and `Atmosphere`'s `Offset`, `Decay`, `Glare` and `Haze`. Haze does not tint the sky itself. `Clouds` are not drawn.
33. **Shadows are simple.** See-through blocks cast none, nothing past 520 studs is shadowed, and there is no darkening in corners. One light only: no `PointLight`, `SpotLight` or `SurfaceLight`.
34. **Reflections are only the sky's six colours.** Nothing mirrors the scene or the sky images themselves.
35. **Two surfaces on one face of a solid block** do not blend with each other: the later one is mixed with the block's colour alone.
36. **Only scripts are copied to a player.** `StarterGui`, `StarterPack` and `StarterGear` are not copied; the places for it are `fill_player` and `fill_character` in the players crate. `Instance:Clone` is missing.
37. **Health is only held and ended.** Nothing regenerates it, `Humanoid.RequiresNeck` is not read, `Model:BreakJoints` is missing, and a dead character whose joints are kept (`BreakJointsOnDeath` false) hangs where it died, in the air too.
38. **`LoadCharacter` does not yield** and loads no appearance: no `HumanoidDescription`, no `CharacterAppearanceId`, no avatar from an account. `Player.Team`, `Teams`, `AllowTeamChangeOnTouch`, `Player:Kick`, `Players.MaxPlayers` and `Player.Presence` do nothing.
39. **A `StarterCharacter` is only copied and stood up.** Its parts follow the root only through `Motor6D` joints, and for an R6 one the height of its legs is not added when it is placed.
40. **A `ForceField` is not drawn,** and only `TakeDamage` asks about it.
41. **Destroyed instances are never released.** A destroyed character leaves the tree but keeps its slots in the `DataModel`, as every destroyed instance does: nothing knows when no script refers to it any more.
42. **Health and the spawn locations are found by walking every instance under `Workspace`,** the first once a step.
43. **The default camera is the classic one only.** `DevComputerCameraMode` is not read, and every `CameraType` but `Custom` leaves the camera where it is. `Invisicam` only turns the pulling in off. One thin ray finds what is in the way, so the edge of the view can still cut into a wall or the ground. A part added to a character while it is hidden is drawn.
44. **`MouseIcon` takes only the pointers this repo draws**, not an image a place names. A pointer is drawn at its image's size in pixels whatever the display's scale.
45. **`Workspace:Raycast` is small.** `RaycastParams` and its result are plain tables, so `typeof` says `table`, and only `FilterDescendantsInstances` and `FilterType` are read. It sees what physics holds: parts that do not collide are passed through, `CanQuery` is not read, and a character is its capsule. No `Blockcast`, `Spherecast` or `Shapecast`.
46. **The picture is not interpolated between steps.** The camera script places the camera before the frame's steps and the frame is drawn after them, so a moving character is drawn ahead of where the camera followed it to, by as many steps as the frame ran.
47. **Only keyframe animations are read.** A `CurveAnimation` is refused. `NumberPose`s, and so face animation, are left out. `GetMarkerReachedSignal` is missing, so a `KeyframeMarker` is reached but fires nothing. `KeyframeSequenceProvider` and the animation clip provider are missing, so a script cannot build or register an animation; clips come from the host.
48. **The clip text cannot be written, and has no markers,** so the packager cannot yet turn an animation from Studio into text for the browser client.
49. **QUIC's limits.** A client that joins in the moment a certificate is renewed may hold the old address and be refused until it asks again, an address without a certificate hash is refused, a browser client has no WebTransport fallback where UDP is blocked, and nothing holds back a client that sends faster than its server reads: what arrives is queued without a limit, on the loopback too.
50. **The coordinator's API is the first cut.** A join that starts a server holds every request behind it until that server is up; a native client cannot check a public authority's certificate against the system's roots; a game server that hangs but does not exit is not told from a healthy one; the player always asks for game 0, place 0; and the windowed player cannot play alone and let others join in one run.
