# Input and the camera

Part of the [headless core design](../core-design.md): input from the host to scripts, and the camera.

The host tells the runtime what the keyboard, the mouse and the window did, and reads back what it must act on. Nothing here names a window type: a native window and a browser canvas use the same calls.

## The host's side

`placewright_core::input` holds plain values:

| Type | Is |
|---|---|
| `Key` | A key, named after its `KeyCode` item (`Key::W`, `Key::LeftShift`). `Key::name()` gives that name; the number comes from the class data. `Key::from_code` takes the UI Events `code` name a page and the native window both use (`KeyW`, `ShiftLeft`) |
| `MouseButton` | `Left`, `Right`, `Middle`: `UserInputType.MouseButton1`, `2` and `3`. `from_index` takes a page's `MouseEvent.button` |
| `InputEvent` | Keys, `Text(char)`, mouse buttons, `MouseMove { position, delta }`, `MouseWheel(f32)`, `FocusLost`, `FocusGained`; `Touch { id, phase, position }`, `Trackpad { pan, pinch }`; `PadConnected`, `PadDisconnected`, `PadButton`, `PadStick`; `Motion` of the sensors, `ScreenKeyboard` and `Devices`; `Menu(bool)` and `Fullscreen(bool)`, of the host's [core menu and window](core-menu.md) |
| `Devices` | What the player has: a keyboard, a mouse, touch, a touch screen, sensors. A host says it once at the start and again when it changes |
| `PadButton`, `Stick`, `PadKind` | A gamepad's buttons and sticks, named after their `KeyCode` items, and whose names its buttons bear. `PadButton::from_standard` takes a page's index |
| `Rumble` | How hard a gamepad's motors are to run |
| `MouseBehavior` | `Default`, `LockCenter`, `LockCurrentPosition` |

`Text` is a letter as the keyboard layout makes it, for [text boxes](gui.md#typing) alone; it comes after the `KeyDown` of its key and fires nothing on `UserInputService`.

Positions are the game's pixels, which the [display's scale](gui.md#layers) makes larger, from the top left of the viewport, Y downwards. The wheel is positive away from the user, one per notch.

On the script crate's `Runtime`:

| Method | Does |
|---|---|
| `push_input(InputEvent)` | Queues an event. It may be called at any time |
| `render_step(dt)` | Runs the part of a frame that comes before it is drawn; see below |
| `set_viewport_size([f32; 2])` | Sets the current camera's `ViewportSize`. If `Workspace.CurrentCamera` is nil, the workspace's first `Camera` becomes current, or one is made |
| `mouse_behavior()` | `UserInputService.MouseBehavior`, or `Default` while a `Modal` button shows, for the host to lock or free the pointer |
| `mouse_icon_enabled()`, `mouse_icon()` | `UserInputService.MouseIconEnabled` and the pointer's image, `Mouse.Icon` or `MouseIcon` |
| `take_rumble()` | The gamepads whose motors are to run differently from now on |
| `take_of_bar(pixels)` | How much of the top bar the host's own buttons take, from its left |
| `text_box_at(pixel)`, `is_typing()` | Whether a tap there begins to type, and whether the player types, for a host with an on-screen keyboard |
| `camera()` | `Workspace.CurrentCamera` as a `CameraView`: the instance, and the `CFrame` and vertical field of view to draw it with, half its height in studs if it is [orthographic](#the-camera), and how much more it takes in across and up for its `ViewStretch`. None if there is no current camera |

A host shows one pointer of one size, which goes by the display's scale as the interface does: ours are drawn anew for it (`cursors::all`), so they are sharp. A free pointer is the system's, wearing our image (`WorldView::worn`). One held where it is, as while the right button turns the camera, is the same image drawn in the picture at the same place and size, and the system's is hidden. One held at the middle (`LockCenter`), as in first person, does not show, unless a script gave it an image, as mouse lock does; `MouseIconEnabled` stays as the game set it.

While the mouse is locked the host reports the movement the user tried to make as `delta` and leaves `position` where the pointer is held.

## One frame

`render_step(dt)` takes the seconds since the previous frame. It does not advance time and resumes no waiting task; `step` does that. In order:

1. Each queued event is delivered in the order pushed: what is held and where the mouse is are updated, the event's `InputObject` is updated, [the interface](gui.md#input) takes it or lets it through, [actions](#actions) hear it, the signal of `UserInputService` fires, and a resumption point follows. So a listener sees the state as of its own event, even when a key goes down and comes up in one frame.
2. The functions bound with `BindToRenderStep` are called with `dt`, lowest priority number first and, among equals, in the order bound. Each runs in its own thread; an error in one is reported and the rest still run.
3. `PreRender(dt)`, then `RenderStepped(dt)`, fire on `RunService`.
4. A resumption point.

The host calls it once a frame, then runs the scheduler steps that are due, then draws with the camera as it is. A host that never calls it, such as the headless command, never fires these signals.

## What an event becomes

| Event | Signal | `UserInputType` | `UserInputState` | `Position` | `Delta` |
|---|---|---|---|---|---|
| `KeyDown`, `KeyUp` | `InputBegan`, `InputEnded` | `Keyboard` | `Begin`, `End` | 0, 0, 0 | 0, 0, 0 |
| `MouseButtonDown`, `MouseButtonUp` | `InputBegan`, `InputEnded` | `MouseButton1`, `2` or `3` | `Begin`, `End` | The pointer, Z 0 | 0, 0, 0 |
| `MouseMove` | `InputChanged` | `MouseMovement` | `Change` | The pointer, Z 0 | The movement, Z 0 |
| `MouseWheel` | `InputChanged` | `MouseWheel` | `Change` | The pointer, Z the turn | 0, 0, 0 |

- A finger is one `InputObject` of type `Touch` from its `Begin` to its `End`, or `Cancel` if the system takes it away. It also fires `TouchStarted`, `TouchMoved`, `TouchEnded` and the gestures, and moves the `Mouse`.
- A gamepad's button is `Begin` when pressed and `End` when let go, `Change` in between for a trigger, with how far it is in `Position.Z`; a stick is `Change` with `Position.X` and `Y`, right and up. A stick or trigger within 0.1 of its rest is at rest. **Proposed.**
- Each signal passes the `InputObject` and `gameProcessedEvent`, which is true when [the interface](gui.md#input) or an [action](#actions) took the event.
- `Position` counts from below the 58 pixels of the top bar, as `GuiObject.AbsolutePosition` does; `GetMouseLocation` counts from the window's corner. **Proposed.**
- An `InputObject` is an instance with no parent. `KeyCode` is the key for the keyboard and `Unknown` otherwise. There is one object for each key, each button, stick and finger, the mouse's movement and the wheel; it is updated for each event, so its change signals fire.
- A `KeyDown` for a key already held is ignored, which drops the repeats a held key sends, except by a text box with the focus. A `KeyUp` or `MouseButtonUp` for something not held is ignored.
- `KeyDown(Space)` also fires `JumpRequest`, once, unless the interface took it.
- `FocusLost` releases every key and then every button held, each with its `InputEnded`, in the order they went down, and then fires `WindowFocusReleased`. `FocusGained` fires `WindowFocused`.

## The script API

- **`UserInputService`:** the signals above; `IsKeyDown(keyCode)`, `IsMouseButtonPressed(userInputType)`, `GetKeysPressed()`, `GetMouseButtonsPressed()`, `GetMouseLocation()`, `GetMouseDelta()`; and the properties `MouseBehavior` and `MouseIconEnabled`. `IsKeyDown` and `IsMouseButtonPressed` give false for anything that is not an item of their enum, and raise `Argument 1 missing or nil` for nil, as Studio does.
- `GetMouseDelta()` is the sum of the movement delivered in the current frame, and zero while `MouseBehavior` is `Default`.
- **`RunService`:** `PreRender`, `RenderStepped`, `BindToRenderStep(name, priority, function)` and `UnbindFromRenderStep(name)`. Binding a name again replaces the function. Unbinding a name that is not bound does nothing. A priority that is not a number raises `Unable to cast RenderPriority to int`, as Studio does.
- These methods and signals are members of their own service only. On any other instance the name is "not a valid member".

- [The input list](../features/input.md) has every member and what is built of it.

## Actions

After the interface, an input goes down one list, highest priority first: the actions bound with `ContextActionService`, the last bound first among equals, and the enabled `InputContext`s, which come before actions of the same priority. A function that returns `Sink` or nothing, or a context with `Sink`, keeps it from those below. `UserInputService` still tells of it, with `gameProcessedEvent` true if a function sank it. **Proposed:** the one list.

- What the interface sank, and what is typed, reaches no action.
- An action unbound while its input is held is told `Cancel`.
- `BindAction` with a touch button makes one on a touch screen, a round button as Studio's in `PlayerGui.ContextActionGui`, up to seven. They are 45 pixels wide, at Studio's places in a frame over the lower right 0.3 by 0.5 of the screen; `SetPosition` places a button's corner in that frame.
- An `InputAction`'s `Bool` is pressed from `PressedThreshold` and released under `ReleasedThreshold`; an axis or a direction is the sum of its bindings. `Pressed` or `Released` fires before `StateChanged`.

The code is in the script crate's `interface` folder: `input` the order of a frame and the delivery, `devices` gamepads and sensors, `touch` the gestures, `actions` and `bindings` the two action systems, `mouse`, `haptics` and `navigation`.

## Gestures

**Proposed**, every number: a finger that stays within 10 pixels and leaves within half a second is a tap, and one that stays for half a second a long press; further is a pan, or a swipe if it leaves the screen fast. Two fingers pinch and turn. `crates/script/src/interface/touch.rs` holds them for `UserInputService` and for GUI objects alike.

## Pictures of buttons

`GetImageForKeyCode` gives `placewright://keys/<name>`, for each of `GLYPHS` in `placewright_core::input`: the buttons of a gamepad by what its maker prints on them, and of a mouse. They are 64 pixels square, white on dark, drawn in code by `placewright-assets` (`glyphs`) and part of every client pack.

## The camera

`crates/script/src/camera` holds the methods. A `Lens` is the camera's place, its picture's size and what it takes in; the methods, `Mouse`, the interface and the host's picture all ask it, so they agree on what is under a pixel.

- The three fields of view are views of one: `FieldOfViewMode` says which stays when the picture changes shape.
- An orthographic camera's rays run side by side from the plane it stands on, and [the renderer draws it so](rendering.md#an-orthographic-camera).
- `ViewStretch` changes what the picture takes in along the axis no other property sets: across, but up where `OrthographicMode` makes the size the width. At 2 it takes in half as much, so things look twice as long. **Proposed:** that way round.
- `Workspace.CurrentCamera` is never nil on a client for longer than a frame: a camera that is destroyed is replaced, and setting another removes the other cameras in `Workspace`.
- `Interpolate` runs in the render step, before the functions bound to it.
- Nothing else in the runtime moves the camera: [the camera script](client-scripts.md#the-camera-script) does.

[The camera list](../features/camera.md) has every member.

## Value arithmetic

Rotation maths is done in 64-bit and stored as 32-bit floats. The numbers match what Studio printed for the same expressions to 5 decimal places.

| Type | Has |
|---|---|
| `CFrame` constructors | `new()`, `new(position)`, `new(position, lookAt)`, `new(x, y, z)`, `new(x, y, z, qX, qY, qZ, qW)`, `new` with 12 numbers, `lookAt(at, lookAt, up?)`, `lookAlong(at, direction, up?)`, `Angles` and `fromEulerAnglesXYZ`, `fromOrientation` and `fromEulerAnglesYXZ`, `fromEulerAngles` with a rotation order, `fromRotationBetweenVectors`, `fromAxisAngle`, `fromMatrix`, and `CFrame.identity` |
| `CFrame` fields | `Position`, `Rotation`, `X`, `Y`, `Z`, `LookVector`, `RightVector`, `UpVector`, `XVector`, `YVector`, `ZVector` |
| `CFrame` methods | `Inverse`, `Lerp`, `ToWorldSpace`, `ToObjectSpace`, `PointToWorldSpace`, `PointToObjectSpace`, `VectorToWorldSpace`, `VectorToObjectSpace`, `GetComponents`, `components`, `ToEulerAnglesXYZ`, `ToEulerAnglesYXZ`, `ToEulerAngles`, `ToOrientation`, `ToAxisAngle`, `Orthonormalize`, `AngleBetween`, `FuzzyEq` |
| `CFrame` operators | `*` with a `CFrame` or a `Vector3`, `+` and `-` with a `Vector3` |
| `Vector3` | `X`, `Y`, `Z`, `Magnitude`, `Unit`; `Dot`, `Cross`, `Lerp`, `FuzzyEq`, `Angle`, `Max`, `Min`, `Abs`, `Ceil`, `Floor`, `Sign`; `+`, `-`, `*`, `/`, `//`, unary minus; `zero`, `one`, `xAxis`, `yAxis`, `zAxis` |
| `Vector2` | `X`, `Y`, `Magnitude`, `Unit`; the same methods, `Angle` with an optional `isSigned`; the same operators; `max` and `min`; `zero`, `one`, `xAxis`, `yAxis` |
| `UDim`, `UDim2` | Their fields; `+`, `-`, unary minus; `UDim2.new` from numbers or two `UDim`s, `fromScale`, `fromOffset`, `Lerp` |
| `Color3` | `R`, `G`, `B`; `new`, `fromRGB`, `fromHSV`, `fromHex`; `Lerp`, `ToHSV`, `ToHex` |
| `NumberRange`, `Rect`, sequences and keypoints, `TweenInfo` | Every documented constructor and field |
| `Font` | `new`, `fromEnum`, `fromName`, `fromId`; `Family`, `Weight`, `Style`, `Bold`, which can be set |
| `BrickColor` | `new` from a name, a number, a `Color3` or three numbers, and the named ones such as `Red`; `Name`, `Number`, `Color`, `r`, `g`, `b`; `palette` and `random` |

The older lower-case names of vectors, colours and frames (`v.x`, `v.magnitude`, `frame.p`, `lerp`) read as the current ones.


- A frame looking at a point straight above or below it takes the X axis as up, as Studio does. Looking at its own position gives a rotation that is not a number, as in Studio.
- A sequence has 2 to 20 keypoints in order of time, the first at 0 and the last at 1. The errors for anything else, and what `tostring` gives for these types, are **Proposed**.
- `Lerp` moves the position in a straight line and the rotation at a steady rate along the shortest turn; a fraction outside 0 to 1 carries on past either end.
