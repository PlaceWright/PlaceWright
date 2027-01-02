# Values and class data

Part of the [headless core design](../core-design.md): the value type every property, argument and signal carries, and the class data filled from the reflection database.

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
| `NumberSequenceKeypoint`, `ColorSequenceKeypoint`, `TweenInfo` | What scripts make sequences and [tweens](tweens.md) from. Only a `Tween` holds one, and none crosses the wire |
| `Other` | A type name and an opaque payload, for any type not listed. It loads and round-trips. Scripts can use every one that [the data types](../features/data-types.md) list; those the reflection database has no type for, such as a `PathWaypoint`, are the classdata crate's `Record` |

`Value::type_name()` gives the script-facing type name (`"number"`, `"Vector3"`, `"Instance"`). Values compare with `==`; a property set to an equal value changes nothing and fires nothing.

The maths on `[f32; 3]` is `value::vector`, and which texts name an asset by its number is `value::asset`.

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
| `Attachment` | `CFrame` | `Position`, `Orientation`, `Rotation`, `Axis`, `SecondaryAxis` | `CFrame`, then the views |
| `BasePart` | `AssemblyLinearVelocity` | `Velocity`, the name files store; a script's is [of one place](physics.md#keeping-it-in-step-with-the-tree) | `AssemblyLinearVelocity`, `Velocity` |
| `BasePart` | `AssemblyAngularVelocity` | `RotVelocity`, the name files store; the same | `AssemblyAngularVelocity`, `RotVelocity` |
| `TriangleMeshPart` | `FluidFidelity` | `FluidFidelityInternal`, the name files store | `FluidFidelity` |
| `TrussPart` | `Style` | `style`, the name files store | `Style` |
| `Humanoid` | `Health` | `Health_XML`, the name files store | `Health` |
| `Lighting` | `TimeOfDay` | `ClockTime` | `TimeOfDay`, `ClockTime` |
| `BasePart` | `Color` | `BrickColor`, the palette colour nearest it | `Color`, `BrickColor` |
| `TextLabel`, `TextButton`, `TextBox` | `FontFace` | `Font`, the item with that face, or `Unknown` | `FontFace`, `Font` |
| `TextLabel`, `TextButton`, `TextBox` | `TextWrapped` | `TextWrap`, which tells of no change, as in Studio | `TextWrapped` |
| `Model` | `WorldPivotData` | `WorldPivot` | `WorldPivot` |
| `ScreenGui` | `ScreenInsets` | `IgnoreGuiInset` | `ScreenInsets`, `IgnoreGuiInset` |
| Any class with a content-id property that files store as a `Content` | The `Content` property (`TextureContent`, `SkyboxBackContent`) | The content id, as a string (`Texture`, `SkyboxBk`) | The `Content` property, then the content id |

The content pairs come from the migrations in the reflection database, which is every pair it describes; the other links and every firing order are listed by hand from observed behaviour, because the database does not describe them.

- `Orientation` is the rotation's angles in degrees applied Z, then X, then Y; `Rotation` is its angles applied Z, then Y, then X. Setting either keeps the position; setting `Position` keeps the rotation. The maths is on the core's `CFrame`.
- `ClockTime` is the hours after midnight as a 32-bit float; `TimeOfDay` is `HH:MM:SS`. A time is kept to the whole second. A `ClockTime` outside the day is midnight: 25.5, 24 and -1 read back as 0. A `TimeOfDay` past the day wraps round: `30:00:00` reads back as `06:00:00`. Text that is not a time changes nothing; Studio raises `bad lexical cast: source type value could not be interpreted as target`.
- `Font` sets the family, weight and style [`Font.fromEnum`](https://create.roblox.com/docs/reference/engine/datatypes/Font#fromEnum) documents; `Unknown` changes nothing. `IgnoreGuiInset` true makes `CoreUISafeInsets` into `DeviceSafeInsets` and leaves the other two alone; false sets `CoreUISafeInsets`. It reads true for `DeviceSafeInsets` only. The firing orders of these three and of `BrickColor` are **Proposed**.
- A view has no default; it reads the stored property's default.

A **spread** is a property that stands for several stored ones: setting it sets each, reading it reads the first, and it changes when the first does. `UICorner.CornerRadius` is one, over `TopLeftRadius`, `TopRightRadius`, `BottomRightRadius` and `BottomLeftRadius`.

A link may also **pull** another property along: when its stored property takes a certain value, the other is set to one too, after the first's signals are queued. `TextScaled` set to true pulls `TextWrapped` to true, and `TextWrapped` set to false pulls `TextScaled` to false; the other two ways pull nothing, and neither does setting what is already so.

- So no instance has `TextScaled` without `TextWrapped`, however it was set: by a script, a tween, a copy, a file or the server. What a server sent may be applied in any order and comes to the same, and each signal fires once.
- Where events are heard at once, a listener of the first finds the other as it was, as in Studio: a script's assignment and a tween go through `signal::set`, which flushes between the two. A change from the server is made whole, so there the listener finds both as they will be.
- A file's properties have no order once read, and are set by name: one that states `TextScaled` true and `TextWrapped` false has neither, as in Studio, whose own files have them in that order. A project laid over a place file sets what its own properties pull along over the place's.
- A style sheet pulls nothing, as in Studio: a rule may say `TextScaled` alone, and `GetStyled` gives each as it is.

A place file that stores an older name (`Font`, `IgnoreGuiInset`, `CornerRadius`) loads to the newer one: the file readers migrate some, and the links take the rest.

The database has no methods or events. The script crate registers each it has, by hand, and [says so](#what-is-not-built) of one it has not.

### The table of the script API

What `ReflectionService` answers is in `classdata/data/api.txt`, which `classdata/src/api.rs` reads the first time a script asks: every class with its members in Studio's order, their types, parameters, capabilities and deprecations. The callbacks, such as `OnInvoke`, are in it too, though `ReflectionService` tells of none. It tells what Roblox has and not what is built here. `scripts/api-table.py` writes it from two sources:

- the public API dump, of the same version as the reflection database: `python3 scripts/api-table.py Full-API-Dump.json 0.751.0`;
- `classdata/data/observed.txt`, for what the dump leaves out or has otherwise, seen by asking `ReflectionService` in Studio.

It is some 670 KB of text and is in the client's program too, since a `LocalScript` may ask (**Proposed**). `scripts/check-features.py` goes by the same table: it fails if the [feature list](../features/index.md) names a class a game's script can come by nowhere.

A capability's bit in a `SecurityCapabilities` is the one place files store, which is not its number in `Enum.SecurityCapability`: `Basic` is item 7 and bit 20.

### What is not built

When a look-up on an instance finds nothing, `script/src/instance/unbuilt.rs` asks the table what the name is. What is found never costs anything, and a name asked for again and again costs a look in a hash table for each class above.

| The name is | The script gets |
|---|---|
| A member a game may use | `CaptureTime is a property of Capture that PlaceWright has not built`, with `method`, `event` or `callback` in place of `property`, and the class that declares it |
| A method Roblox keeps from games | A function that raises `The current thread cannot call 'IsEdit' (lacking capability PluginOrOpenCloud)` when it is called, as in Studio |
| A property, event or callback kept from games | The same error with `read` or `write`, `connect`, or `assign` when a callback is set; no callback can be read. Studio gives the event and raises at `Connect`; here the read raises |
| In the table as a property no script sees, or not in it | `Nope is not a valid member of Part "Workspace.Part"`, as in Studio |

- A write to a method or an event is the last of these, as in Studio. `GetPropertyChangedSignal`, `IsPropertyModified`, `GetStyled` and `GetStyledPropertyChangedSignal` say of a property what a read does.
- `Instance.new` and `GetService` say the same of a class or a service the class data lacks: `Sparkles is a class that PlaceWright has not built`. It lacks none the table has.
- **The line for the developer.** The first use of each on a side also writes a warning, since a `pcall` can hide the error: `PlaceWright has not built Capture.CaptureTime (property), first used by Workspace.Script, line 12`. It goes to the host's output, which is the terminal or the browser's console, and not into `LogService`: a game that listens to `MessageOut` or reads the history finds nothing there that Roblox would not have written (**Proposed**). A name that is nobody's and one kept from games have no line.

To count what is missing, by class: `cargo test -p placewright-script --test all count_what_is_missing -- --ignored --nocapture`.

### Serialized values

`classdata/src/serialized.rs` has the bytes of `SerializationService:SerializeValue`: a byte for the type, then the value, little-endian. The types are [those of attributes](#values) with more beside them, such as a list, a table with keys and a `buffer`. A `Font`'s cached face is written empty, where Studio writes a path of its own.

### What the database leaves out

Three more things are listed by hand in the classdata crate, from observed behaviour:

- **Defaults of properties files do not store.** The database learns defaults from saved files, so it has none for `UserInputService.MouseBehavior` (Default), `MouseIconEnabled`, `MouseEnabled` and `KeyboardEnabled` (true), `MouseIcon` (empty), `MouseDeltaSensitivity` (1) and `Camera.ViewportSize` (1, 1), nor for `Humanoid.Health` (100), `Jump`, `Sit` and `PlatformStand` (false), `MoveDirection` and `WalkToPoint` (zero) and `FloorMaterial` (Air), nor for a part's `AssemblyLinearVelocity` and `AssemblyAngularVelocity` (zero), nor for `Motor6D.Transform` (no turn and no move) and `Animation.AnimationId` (empty), nor for a mesh's `CollisionFidelity` (Default) and `FluidFidelity` (Automatic), `TrussPart.Style` (AlternatingSupports), and `LocalTransparencyModifier` of a part or a decal (0). A property that has no default here and that nothing works out reads `nil` in a script; [known gaps](known-gaps.md) says which are left.
- **The parts of a `Tween`.** `Tween.TweenInfo`, that a `Tween` is not creatable, and `PlaybackState`'s default, `Begin`.
- **Older names of enum items.** The database lists an item under its current name only. `Enum.KeyCode.Unknown` finds the item numbered 0, which reads back as `Enum.KeyCode.None`, as in Studio.
