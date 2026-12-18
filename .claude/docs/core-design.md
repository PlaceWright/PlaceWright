# The headless core: design

Status: **Proposed**, except where a section says otherwise. This is the working design for [M3](roadmap.md#m3-headless-core-m). It states the interfaces the crates share, so that each can be built and tested on its own.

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
11. [To verify](#to-verify)
12. [Known gaps](#known-gaps)

## Crates

| Crate | Depends on | Client-safe |
|---|---|---|
| `placewright-core` | Nothing of ours, and nothing from `rbx-dom` | Yes |
| `placewright-classdata` | core, `rbx_reflection_database`, `rbx_types` | Yes |
| `placewright-script` | core, `mlua` with the `luau` feature | Yes |
| `placewright-place` | core, classdata, `rbx_dom_weak`, `rbx_binary`, `rbx_xml` | No |
| `placewright-cli` | All of the above | No |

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

The database has no methods or events. Those are listed by hand in the script crate for now and will come from the public API dump when the script API widens.

## The instance tree

`DataModel` owns every instance in an arena. `InstanceId` is an index plus a generation, so a stale id is detected and never aliases a new instance. Ids are meaningful only inside one `DataModel`.

An instance holds its class name, its `Name`, its parent, its children in insertion order, and only the properties that were explicitly set. Reading an unset property returns the class default.

The root is the `DataModel` instance itself (`game`). It cannot be destroyed or reparented and is left out of full names. Services are its children and are found by class.

| Operation | Behaviour |
|---|---|
| `create(class)` | Fails for an unknown class or one that is not creatable. The new instance has no parent. `create_unchecked` skips the creatable check, for the loader |
| `create_service(class)` | For the loader and `GetService`: creates a service under the root, or returns the existing one |
| `get(id, property)` | Fails with "`X` is not a valid member of `Class` \"`Full.Name`\"" for an unknown property. An unset property with no known default reads as nil |
| `set(id, property, value)` | Same failure for unknown; fails for read-only and for a wrong type. An integer is accepted where a number is wanted, a number where an integer or a string is wanted, nil for an instance reference, and a string for content. Equal value: no change, no event. `set_unchecked` stores any value under any name, for the loader |
| `set_parent(id, parent)` | Fails if it would create a cycle, or if the instance is destroyed (its parent is locked) |
| `destroy(id)` | Fires `Destroying`, sets the parent to nothing and locks it, then destroys each child the same way. Listeners still receive the events of the destruction itself; after those are queued, every connection in the destroyed subtree is disconnected. The id stays valid until `release(id)` frees it |
| `children`, `descendants`, `find_first_child`, `find_first_child_of_class`, `full_name`, `is_a`, `is_descendant_of`, `service` | As the script API of the same name |

`Name` and `Parent` are handled as properties by `get` and `set` too, so the binding has one path.

## Signals

The core never calls a listener. A change **queues** events; the host takes them out and calls the listeners while holding no borrow of the `DataModel`. That is what lets a listener written in Luau read and change the tree.

- `connect(id, signal, listener) -> ConnectionId`, `disconnect(connection)`, `is_connected(connection)`.
- `Listener` is `Rc<dyn Fn(&[Value])>`.
- `Signal` is one of: `Changed`, `PropertyChanged(name)`, `ChildAdded`, `ChildRemoved`, `DescendantAdded`, `DescendantRemoving`, `AncestryChanged`, `Destroying`, or `Named(name)` for signals a service fires itself, such as the scheduler's per-step signal.
- `fire(id, signal, args)` queues one call per listener connected **at that moment**, in connection order.
- `take_pending() -> Vec<PendingCall>` empties the queue. A `PendingCall` carries the connection, the listener and the arguments. The host skips a call whose connection has since been disconnected.
- `flush(&Rc<RefCell<DataModel>>)` is the helper that does this in a loop until the queue is empty. After 10 rounds it drops what is left and returns an error, so two listeners cannot ping-pong for ever.

### Deferred and immediate

Both modes are supported. Which one applies is read from `Workspace.SignalBehavior`: Immediate means immediate; Deferred and AncestryDeferred mean deferred. The Baseplate is Deferred.

- **Deferred:** the queue is flushed at the scheduler's resumption points, never in the middle of the code that caused the event.
- **Immediate:** the binding flushes after every script call that changed the tree, so listeners run before that call returns to the script.

The core is the same in both. Only when the host flushes differs.

## Observed event order

**Decided: follow this.** It is the order Studio 0.751 produced, measured by connecting to every signal on a small tree and recording the calls.

Setting `C.Parent` from nothing to `B`, where `C` has a child `D` and `B` is under `A`:

1. `DescendantAdded` for each added instance, parents before children (`C`, then `D`); for each, on every new ancestor from the nearest outward (`B`, then `A`).
2. `ChildAdded(C)` on `B`.
3. `AncestryChanged(C, B)` on the descendants first, deepest first (`D`), then on `C`.
4. `Changed("Parent")` on `C`, then its `PropertyChanged("Parent")`.

Removing (`C.Parent = nil`) mirrors it: `DescendantRemoving` in the same order as step 1, `ChildRemoved(C)` on the old parent, `AncestryChanged(C, nil)`, then the two property signals.

Moving between two parents: `DescendantRemoving` only on ancestors that are lost, `ChildRemoved` on the old parent, `DescendantAdded` on ancestors that are gained, `ChildAdded` on the new parent, then `AncestryChanged` and the property signals. An ancestor common to both sees neither a removing nor an added.

`Destroy`: `Destroying` on the instance, then the removal sequence above, then each child in turn: its `Destroying`, its removal from its parent, its property signals.

A property set: `Changed(name)` then `PropertyChanged(name)`. Setting the same value fires nothing.

## The task scheduler

`Scheduler<T>` in the core orders work; it does not know what a task is. The script crate uses it with Luau threads as `T`.

- Time is simulated. `step(dt)` advances it; nothing reads a clock. The host steps at a fixed rate (60 per second by default).
- Spawning is not the scheduler's business: the host resumes a spawned task at once, so there is nothing to order.
- `defer(task)`: runs at the next resumption point.
- `delay(seconds, task)` and `wait(seconds, task)`: run at the first step whose time is at or after the deadline. A wait of zero still waits one step.
- `cancel(handle)`.
- Tasks due at the same step run in the order they were scheduled, even when their deadlines differ.
- Due and deferred tasks are handed to the host one at a time, so a running task can cancel a later one in the same step.
- A chain of deferred tasks that keep deferring more is cut off at a depth of 80 in one resumption point; the rest wait for the next. The same limit caps rounds of signal flushing. The host is told when the limit is hit.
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

Scripts start when the place has loaded: every `Script` under `Workspace` or `ServerScriptService` whose `Enabled` is true (the property is `Disabled` in older files) and whose `RunContext` is not Client or Plugin, each in its own thread, with `script` set. Starting scripts, and running a chunk for the host, each end with a resumption point. `LocalScript`s do not run in the headless core; there is no client yet. A `ModuleScript` runs once on first `require` and its result is cached.

## Place loading

`placewright_place::load(bytes, &ClassDb) -> Result<DataModel>` takes bytes and detects the format. It uses the bundled reflection database explicitly.

- Top-level instances become services, matched by class. Anything that is not a known service class is skipped, which covers `PluginToolbar` and `FilteredSelection`. The Baseplate loads as 84 instances from either format. Service order can differ between the two formats; nothing else does.
- A content id is stored under both its stored name (`TextureContent`) and its script name (`Texture`), the second as a string.
- The readers are built with the feature that forces the bundled database, because by default they consult the machine before any database can be passed in.
- A truncated or corrupted file returns an error; see [known gaps](#known-gaps) for the limit of that.
- Properties are stored under their script names. Unknown properties are kept as `Other` in both formats.
- Per-instance bookkeeping (`UniqueId`, `HistoryId`, `SourceAssetId`, `Capabilities`, `DefinesCapabilities`, `SerializedOverrides`) is dropped.
- References are resolved to `InstanceId`s after every instance exists.
- The result is deterministic: children keep file order.

## The command

`placewright tree <place>` prints the instance tree: class, name, and with `--properties` every explicitly set property, sorted.

`placewright run <place> [--script <file.luau>]... [--steps N]` loads the place, starts its scripts and the given scripts, steps the scheduler N times at 60 steps per simulated second (60 by default) and prints the output. `print` goes to standard output, warnings and errors to standard error, and the command fails if any script raised an error.

## To verify

1. What `SignalBehavior.Default` means today. The design treats it as Deferred.
2. Whether a string is accepted where a number is wanted. Studio raised no error for `Transparency = "x"`; the design rejects it.
3. The depth limit on re-entrant signals and deferred tasks, and its error text. The design uses 10 rounds for a signal flush and 80 for a chain of deferred tasks.
4. The exact text of each error message beyond the four measured: "not a valid member", the locked parent, the circular reference, and "Unable to create an Instance of type". Unverified: read-only, wrong type, not a service, and parenting an instance to itself. Also whether "not a valid member" shows the full name or the name alone: the measurement used an instance with no parent, where the two are the same.
6. How a number converts to a string when assigned to a string property. The core uses the shortest form that round-trips.
7. Script-facing details that were guessed: the error texts of `require` and `GetPropertyChangedSignal`, `WaitForChild` warning after 5 seconds with no timeout and returning nil silently with one, the legacy `wait` having a 1/30 second minimum, and `Stepped` receiving the time and the step length.
5. Where `DescendantAdded` on a new-only ancestor falls relative to `ChildRemoved` when moving between parents.

## Known gaps

These are not built. Each is needed by the milestone named.

1. **Linked properties.** Some properties are views of another: `Position` and `Orientation` of `CFrame`, `ClockTime` of `TimeOfDay`, `Texture` of `TextureContent`. The loader fills the content-id pairs once at load; nothing keeps any pair in step afterwards, and `Position` and `ClockTime` read as nil. Needed for M4 slices 2 and 3.
2. **No execution limit.** A script that loops for ever without yielding hangs the host. Needed before developers' own scripts run (rung 2).
3. **No `BrickColor` value.** `SpawnLocation.TeamColor` loads as an opaque value.
4. **Hostile place files.** `rbx-dom`'s binary reader panics on some malformed input and sizes allocations from the file's own counts. The loader checks the framing first and catches panics, so truncated and corrupted copies of the Baseplate return errors, but a crafted file can still abort the process. Acceptable while the packager reads only the developer's own files.
5. **`WaitForChild` in immediate mode** misses a child that is renamed to the awaited name after it was parented.
6. **The script API's methods and events are listed by hand.** They move to the public API dump when the script API widens (rung 2).
