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
11. [The transport](#the-transport)
12. [To verify](#to-verify)
13. [Known gaps](#known-gaps)

## Crates

| Crate | Depends on | Client-safe |
|---|---|---|
| `placewright-core` | Nothing of ours, and nothing from `rbx-dom` | Yes |
| `placewright-classdata` | core, `rbx_reflection_database`, `rbx_types` | Yes |
| `placewright-script` | core, `mlua` with the `luau` feature | Yes |
| `placewright-place` | core, classdata, `rbx_dom_weak`, `rbx_binary`, `rbx_xml` | No |
| `placewright-cli` | All of the above | No |
| `placewright-transport` | `crc32fast` only | Yes |

The core owns its value type, its class data structures and its tree. `rbx-dom` types stop at the classdata and place crates, which convert them. That keeps the core ours: its values can gain a wire format for replication without waiting on another project.

Everything is single-threaded. Shared state is `Rc<RefCell<..>>`; nothing needs `Send`.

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

Step 3 and step 5 are the resumption points.

## The Luau binding

One Luau state per `DataModel`. Scripts see instances, values and signals, and nothing of the host: no files, sockets, processes, environment or wall clock.

- **Globals:** `game`, `workspace`, `Instance.new`, `Enum`, `task` (`wait`, `spawn`, `defer`, `delay`, `cancel`), `wait`, `print`, `warn`, `typeof`, `require` for ModuleScripts only, and constructors for `Vector3`, `Vector2`, `Color3` (`new`, `fromRGB`), `CFrame.new` (position only), `UDim`, `UDim2`.
- **Removed:** `loadstring` and the built-in `require`.
- **Instances** are userdata. Indexing tries, in order: a property, a method, a signal, a child by name; otherwise the "not a valid member" error. Two references to one instance are equal.
- **Methods:** `FindFirstChild`, `FindFirstChildOfClass`, `WaitForChild`, `GetChildren`, `GetDescendants`, `IsA`, `IsDescendantOf`, `GetFullName`, `Destroy`, `GetPropertyChangedSignal`, and `GetService` on `game`.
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

Scripts start when the place has loaded: every `Script` under `Workspace` or `ServerScriptService` whose `Enabled` is true (the property is `Disabled` in older files) and whose `RunContext` is not Client or Plugin, each in its own thread, with `script` set. Starting scripts, and running a chunk for the host, each end with a resumption point. `LocalScript`s do not run in the headless core; there is no client yet. A `ModuleScript` runs once on first `require` and its result is cached.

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

## The command

`placewright tree <place>` prints the instance tree: class, name, and with `--properties` every explicitly set property, sorted. Views are not listed; the properties that hold their values are.

`placewright run <place> [--script <file.luau>]... [--steps N] [--timeout <seconds>]` loads the place, starts its scripts and the given scripts, steps the scheduler N times at 60 steps per simulated second (60 by default) and prints the output. `print` goes to standard output, warnings and errors to standard error, and the command fails if anything was written as an error. `--timeout` sets the script timeout, measured on the machine's clock; 0 means no limit.

## The transport

`placewright-transport` carries messages between a client and a game server. It knows nothing of the core. The interface, the frame layout and the hand-written payload encoding are **Proposed**.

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
- **Addresses** are strings the transport parses.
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

The first messages are `Control`: `Hello { build_id }`, `Ping { sequence }`, `Pong { sequence }`, kinds 1 to 3.

### The loopback

`LoopbackNetwork` is one in-process network of named listeners: `listen(name)`, `connector()`, `connect(name)`. Every message crosses as a copy of its encoded bytes, so the two ends share no Rust value and a replication bug shows in single player. A connection opens at once, loses nothing and keeps order on both channels, and refuses a datagram over 1200 bytes. Dropping a listener frees its name and closes the connections it has not accepted.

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

## Known gaps

These are not built. Each is needed by the milestone named.

1. **No `BrickColor` value.** `SpawnLocation.TeamColor` loads as an opaque value.
2. **Hostile place files.** `rbx-dom`'s binary reader panics on some malformed input and sizes allocations from the file's own counts. The loader checks the framing first and catches panics, so truncated and corrupted copies of the Baseplate return errors, but a crafted file can still abort the process. Acceptable while the packager reads only the developer's own files.
3. **`WaitForChild` in immediate mode** misses a child that is renamed to the awaited name after it was parented.
4. **The script API's methods and events are listed by hand.** They move to the public API dump when the script API widens (rung 2).
