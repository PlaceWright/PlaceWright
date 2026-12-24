# The instance tree, signals and event order

Part of the [headless core design](../core-design.md): the tree, its signals, and the order in which they fire.

## The instance tree

`DataModel` owns every instance in an arena. `InstanceId` is an index plus a generation, so a stale id is detected and never aliases a new instance. Ids are meaningful only inside one `DataModel`.

An instance holds its class name, its `Name`, its parent, its children in insertion order, and only the properties that were explicitly set. Reading an unset property returns the class default. A [view](values-and-class-data.md#linked-properties) is never held: reading one reads the stored property, and setting one sets it.

The root is the `DataModel` instance itself (`game`). It cannot be destroyed or reparented and is left out of full names. Services are its children and are found by class.

| Operation | Behaviour |
|---|---|
| `create(class)` | Fails for an unknown class or one that is not creatable. The new instance has no parent. `create_unchecked` skips the creatable check, for the loader |
| `create_service(class)` | For the loader and `GetService`: creates a service under the root, or returns the existing one |
| `get(id, property)` | Fails with "`X` is not a valid member of `Class` \"`Full.Name`\"" for an unknown property. An unset property with no known default reads as nil |
| `set(id, property, value)` | Same failure for unknown; fails for read-only ("Unable to assign property `X`. Property is read only") and for a wrong type ("Unable to assign property `X`. `Vector3` expected, got `number`"). An integer is accepted where a number is wanted, a number where an integer or a string is wanted, nil for an instance reference, and a string for content; the binding accepts [more](scheduler-and-luau.md#setting-a-property-from-a-script). Equal value: no change, no event. `set_unchecked` stores any value under any name, for the loader |
| `set_parent(id, parent)` | Fails if the parent is the instance itself, if it would create a cycle, or if the instance is destroyed (its parent is locked) |
| `destroy(id)` | Fires `Destroying`, sets the parent to nothing and locks it, then destroys each child the same way. Only the parent is locked: the other properties of a destroyed instance can still be read and set. Listeners still receive the events of the destruction itself; after those are queued, every connection in the destroyed subtree is disconnected. The id stays valid until `release(id)` frees it |
| `children`, `descendants`, `find_first_child`, `find_first_child_of_class`, `full_name`, `is_a`, `is_descendant_of`, `service` | As the script API of the same name |

`Name` and `Parent` are handled as properties by `get` and `set` too, so the binding has one path.

**Reading as a kind.** `read(id)` gives a `Reader`, for code that wants a property as one kind of value: `number(name, otherwise)`, `flag`, `vector`, `cframe`, `instance` and so on. A property that is missing or of another kind gives the fallback or `None`, never an error. `number` also takes the fallback for a number that is not finite; `number_or_infinite` is for a property where infinity means no limit.

**Kept with an instance.** `attached::<T>(id)` gives the one `T` kept with an instance, made from `T::default()` when first asked for and dropped when the instance is released. It is for state made from an instance's properties that everything reading the tree must share, and the tree never reads it. [A terrain's voxels](terrain.md#the-live-grid) are its one use.

**The journal.** After `record_changes()` the tree keeps a list of what changed, in order, until `take_changes()` empties it: `Property { id, property }` for each stored property that took another value, `Name` among them, and `Parent { id, from }`, with the parent it had, for each instance that went under another parent or under none. Destroying records every instance of the subtree. An entry says what changed and not what to; whoever takes the journal reads the tree as it is by then. It is below signals: a change is recorded however it was made, [quietly](physics.md#keeping-it-in-step-with-the-tree) too, and no listener runs. A tree that was never asked keeps none. [Replication](client-and-server.md#what-a-client-is-told) uses it. `follow()` opens another list that is read and let go on its own, so one reader does not empty the next one's; [the parts index](physics.md#the-parts-index) has one, and so have [collections](#tags) while there are any. `set_value(id, property)` reads a stored value by the name the journal gives.

**What moved, and from where.** From `record_places()` to `take_places()` the tree notes the first `CFrame` each instance had before it changed, and the `Transform` of each `Bone`, however it was changed. What came into `Workspace` meanwhile is left out. A client has [the last step](client-and-server.md#one-frame-of-both-sides) noted, to show it.

## Signals

The core never calls a listener. A change **queues** events; the host takes them out and calls the listeners while holding no borrow of the `DataModel`. That is what lets a listener written in Luau read and change the tree.

- `connect(id, signal, listener) -> ConnectionId`, `disconnect(connection)`, `is_connected(connection)`.
- `Listener` is `Rc<dyn Fn(&[Value])>`.
- `Signal` is one of: `Changed`, `PropertyChanged(name)`, `ChildAdded`, `ChildRemoved`, `DescendantAdded`, `DescendantRemoving`, `AncestryChanged`, `Destroying`, or `Named(name)` for signals a service fires itself, such as the scheduler's per-step signal. The tree itself also fires a named signal on the parent of a child that is renamed, which `WaitForChild` listens to.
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

A [linked property](values-and-class-data.md#linked-properties) set: the same pair for each property the link fires, in the link's order, whichever of them was set. Setting `Position` fires for `CFrame`, `Position`, `Orientation`, then `Rotation`; setting `ClockTime` fires for `TimeOfDay`, then `ClockTime`; setting `Texture` fires for `TextureContent`, then `Texture`. Studio also fires `AssemblyCenterOfMass` between `Position` and `Orientation`; that belongs to physics and is not fired here.

## Tags

An instance's tags are its `Tags` property, a `tags::Tags`: a list of distinct names in the order they were added. The tree keeps an index from each tag to the instances under the root that have it, brought up to date wherever a property is stored or an instance moves, so `tagged(tag)` walks nothing. An instance that gains a tag, or comes into the tree with one, fires the tag's added signal on `CollectionService`; one that loses it or leaves fires the removed signal. `Changed` does not fire for tags. They load from place files and [replicate](client-and-server.md#the-messages) as any property.

A `Collection`, from `CollectionService:CreateCollection(selector)`, keeps a journal of the tree of its own (`DataModel::follow`) and at the end of each round of signals looks again only at the instances a change can have brought in or put out. A selector with `:in-radius` is looked for afresh once a step.

## Pivots and scale

`placewright_core::model` works on the tree alone, so scripts, tests and other crates share it.

- A part's pivot is its `CFrame` times `PivotOffset`. A model's is its `PrimaryPart`'s, or else its `WorldPivot`, which is the middle of its bounding box until something sets it.
- `pivot_to` remembers where each part is from the pivot for as long as nothing else moves the part, so moving a model many times adds up no rounding.
- `scale::scale_to` multiplies the lengths under a model, and what follows from them, by the change of its `Scale`, and remembers each value at scale 1 so that scaling back is exact. **Proposed:** forces go by the fourth power, torques by the fifth and spring stiffness and damping by the third, which moves a scaled model as the first moved.

## The end of a game

A host that stops calls `Runtime::begin_close()`, which fires `Close` and runs each function given to `game:BindToClose`, each in its own thread, with a `CloseReason`: `ServerEmpty` if there are no players and `DeveloperShutdown` otherwise. It then goes on giving the server its turns until `Runtime::is_closed()`, for 30 seconds at most, as documented for Roblox. `BindToClose` raises on a client.
