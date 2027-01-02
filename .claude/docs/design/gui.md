# The interface

Part of the [headless core design](../core-design.md): GUI objects from the tree to the picture. What each class and property does is in the [feature list](../features/gui.md); the places that show it are [the GUI place](../gui-place.md) and [the viewports place](../viewports-place.md). Text is laid out by [the text crate](text.md), and quads are drawn by [the renderer](rendering.md#gui).

**Proposed:** all of this. The public documentation says what properties are for, and seldom exact numbers or order; what to check in Studio is in [to-verify](to-verify.md), from 153 on.

## Who does what

| Piece | Does |
|---|---|
| `crates/starter/src/interface.rs` | Copies `StarterGui` into `PlayerGui` |
| `crates/gui`, `Gui` | Keeps what the tree says of its interfaces, dresses it by its style sheets, lays it out, finds what is under the pointer, drags, and types in text boxes. It draws nothing and knows no Luau |
| `build.rs` and `bar.rs` in it | What the engine's own interfaces share: making instances, rounding corners, the palette, and the numbers of the top bar |
| `crates/script/src/interface/gui.rs` | The signals and methods, layout on demand for what a script reads, and input offered to the interface before the game |
| `drags.rs`, `paths.rs`, `layouts.rs`, `styles.rs` beside it | The members of `UIDragDetector`, of `Path2D`, of layouts and scrolling, and of style sheets |
| `core_gui.rs`, `cursor.rs`, `ads.rs` beside it | `StarterGui` and `PlayerGui`'s settings; the [gamepad's pointer](#the-gamepads-pointer); [`AdGui`](#ads) |
| `crates/scene/src/gui/`, `GuiPainter` | Turns each layer into the renderer's quads and keeps the atlas of letters |
| `crates/scene/src/viewports.rs` | What each `ViewportFrame` shows, as a frame of the renderer's own |
| `crates/client/src/fonts.rs`, `FontFeed` | Fetches the fonts text asks for from the pack |

All of it is client-safe, and the native player and the browser client run the same code. A runtime with no local player has no interface: `start_client_scripts` attaches it.

## StarterGui

- The client copies each child of `StarterGui` into its player's `PlayerGui`, once it has a character and again with every new one. The server never hears of the copies. **Proposed**, for the reason that what an interface shows is its player's own business.
- With a new character the last copies are destroyed first, except a `ScreenGui`, `SurfaceGui` or `BillboardGui` whose `ResetOnSpawn` is off, which stays as it is and is not copied again.
- What a script put into `PlayerGui` itself stays. What the server put there goes as [players](players.md#loading-a-character) says.

## Keeping up with the tree

`Gui::refresh` takes the tree's [journal](instance-tree.md#the-instance-tree) and reads again only the instances that changed. It then lays out again only the objects whose place, size or words can have changed, and marks the layers they are in. It runs before each frame is drawn, before each input event, and when a script reads a worked-out property such as `AbsoluteSize` or `TextBounds`, so a script that sets a size and reads the result on the next line gets the new one.

A game server's replicator takes its tree's journal; the interface takes the client's, which nothing else does.

## Layers

A layer is a `ScreenGui` in the local player's `PlayerGui` or in `CoreGui`, or a `SurfaceGui` or `BillboardGui` in either or in `Workspace`. A layer that is not `Enabled` is not laid out.

- **Order.** World layers come before screen ones, the farthest first and those `AlwaysOnTop` last. Screen layers go by `DisplayOrder` and then by their order in the tree, those in `CoreGui` over all of those in `PlayerGui` whatever either's `DisplayOrder`, as on Roblox. A press goes to the uppermost first. In `CoreGui` are the engine's own: the [chat](chat.md) and its button, what the [default scripts](client-scripts.md#the-default-scripts) show, the panel for a [player's look](appearance.md#a-players-own-look) and the words of a pause. The [core menu](core-menu.md) is over the whole picture. The touch controls and `ContextActionService`'s buttons are in `PlayerGui`, as on Roblox, and go by their `DisplayOrder`.
- **The top bar.** Pixels count from 58 below the window's top. `ScreenInsets` `CoreUISafeInsets` gives the room below that bar, `DeviceSafeInsets` the whole window with its top at -58, `None` that and what is beside [a camera in the screen](android-player.md#the-screen), and `TopbarSafeInsets` the bar itself, right of its buttons: the [core menu's](core-menu.md), the [chat's](chat.md) and the [player list's](client-scripts.md#the-list-of-players). With all three it begins at 164, as in Studio, and `GuiService.TopbarInset` says the same and tells of each change. `GuiService:GetGuiInset` gives 0, 58 and 0, 0.
- **The display's scale.** A GUI's pixel is as many of the window's as the display is set to show things larger, 1.75 at 175%, as in Studio. All the game sees is in its own pixels: `ViewportSize`, rounded up to whole ones, the pointer and fingers. `Display` in `placewright-view` turns one into the other for both hosts, and the painter paints in the window's pixels, so edges and letters are sharp. A `SurfaceGui` keeps its own pixels.
- **`SurfaceGui`.** On the face of its `Adornee`, or else its parent, 0.01 studs or so off it, and seen from the front only. `SizingMode` `FixedSize` stretches `CanvasSize` over the face; `PixelsPerStud` takes the size from the face.
- **`BillboardGui`.** Its size's scale is in studs and its offset in pixels. It is put on whole pixels of the window, so its words stay sharp at every distance. `AlwaysOnTop` makes it a layer over the picture, under every `ScreenGui`.
- A `MaxDistance` of 0 is no limit.
- **Light.** `LightInfluence` mixes the GUI's own colours, times `Brightness`, with the same colours in the light a part's face has there, shadows among it. Haze and the tone curve lie over both: see [layers in the world](rendering.md#layers-in-the-world).

## Layout

Each object is worked out from its parent's box:

1. `Size` and `Position` of the room the parent gives, its box less its `UIPadding`, or the canvas of a `ScrollingFrame`.
2. `SizeConstraint`, then `AutomaticSize`, which grows to the words and what is inside, then `UISizeConstraint`, then `UIAspectRatioConstraint`.
3. `AnchorPoint`, and `UIScale`, which scales the object's size, its offsets inside, its words, corners and strokes. One in a `ScreenGui` scales what is in it and not the `ScreenGui`.
4. A layout among the children places them in place of their `Position`. It skips an object that is not `Visible`.
5. `Rotation` adds to the parent's and turns about the object's middle.

- **A negative `Size`** goes left or up from the object's corner. `AbsolutePosition` and `AbsoluteSize` tell of that corner and the negative size, a list takes the size off its line, and `AnchorPoint` counts along it, as in Studio. The solver keeps the sign; `Placed` holds the box itself, with `back` for the sides that go back, so drawing, clicks and what is inside meet only an upright box. A `UISizeConstraint` or an automatic side makes a size positive or nothing. Studio lays what is in a negative `ScrollingFrame` out as if it had no width; ours lies in its box.
- A folder between two objects is passed through: what is in it is laid out against the nearest GUI object above, but no layout places it.
- Boxes are kept in fractions and drawn on whole pixels, unless they are turned.
- **Clipping** is by upright boxes. A turned object clips nothing, as Roblox documents of `ClipsDescendants`.
- Text is fitted by [the text crate](text.md); `TextScaled` picks the largest whole size that fits, up to 100 or the `UITextSizeConstraint`.
- Where two components do the same job, the first counts. Every `UIStroke` is drawn.

### Automatic sizes

These follow what Studio does with the same objects; `crates/gui/tests/all/automatic.rs` holds the measurements.

An object with `AutomaticSize` is measured twice on its open axes. First its children are given a room: all there is if a list, a grid or another layout that places in turn is among them, and its own `Size` if not. It takes the size they then need. Then they are given that size as their room, and it grows to what they need now, but does not shrink. It is not measured a third time, so a child of `{1, 0}` beside one of 100 in a row leaves the row 100 wider than its share.

- **All the room there is** is what the parent has. An automatic parent has what its own parent has, and so on up. It is less where `Position` and `AnchorPoint` put the object, is limited by the `MaxSize` of each on the way, and is multiplied by its `UIScale`.
- **`MaxSize`** limits `Size`, the room and the object's own words. What is in the object may still take it past the limit.
- **With no layout,** a child counts as far as it reaches, and so does what sticks out of a child, but for what a `ScrollingFrame` scrolls. A child sized by scale on an open axis counts by what is in it.
- **With a list,** only the items' own sizes count.
- An object automatic both ways takes no notice of its `UIAspectRatioConstraint`.

### Flexible lists

- `Fill` and `UIFlexItem` keep to each item's `UISizeConstraint`, and what one item cannot take goes to the others. An automatic list shrinks its items to its room and does not grow them.
- Across the list, `Fill` makes an item as wide as the room, wider or narrower. An item with a `UIAspectRatioConstraint` is left as it is. `ItemLineAlignment` `Stretch` makes it as thick as its line.
- An item whose length changed is measured again across, so wrapped words are as tall as their new width needs.
- A list that wraps, and a grid, break at all the room there is when their parent is automatic.

## Drawing order

`Gui::steps` gives a layer's objects in the order to draw. Under `Sibling` an object is above its parent and, among siblings, goes by `ZIndex` and then by tree order. Under `Global` `ZIndex` counts over the whole layer. A `CanvasGroup` is drawn as one picture.

Within an object: outline that a solid fill hides, background, border, image or viewport, words, then the outlines over them; the bars of a `ScrollingFrame` go over what is in it.

- A `UIStroke` or `UIShadow` with a `ZIndex` of its own goes among those of its kind by that. A shadow is under its object's background, or with `Inset` over it.
- A `UICorner` does away with `BorderSizePixel`'s border, and a border fades with `BackgroundTransparency`.
- `TextStrokeTransparency` draws an outline 1 pixel wide. A half-clear outline is drawn as one picture, so where letters meet it does not show twice.
- A button with `AutoButtonColor` keeps 0.8 of its colour under the pointer and 0.65 pressed.
- A scroll bar is a rounded thumb with no track. With an image of the game's own at either end or in the middle it is the three of them, the ends as long as the bar is thick.
- **Shadows.** A `UIShadow` is blurred by a bell curve whose deviation is half its `BlurRadius`, and `Spread` makes it larger on each side. On words each glyph casts it.
- **Ready-made looks.** Each `FrameStyle` and `ButtonStyle` but `Custom` is colours, a border, corners and a shadow of our own, after what the public reference shows, in place of the object's background and border, and pads what is in it.
- **Paths.** A `Path2D` is cut into straight pieces no further than 0.1 pixels from the curve, with round joints.

## Viewports

A `ViewportFrame` paints one quad, `GuiPaint::View`, that shows a picture the renderer draws of [a world of its own](rendering.md#pictures-within-the-picture). `viewports` in the scene crate makes that world for each one that shows: every part in it, through what is a model, a folder or a `WorldModel`, seen by its `CurrentCamera`, in the plain light its `Ambient`, `LightColor` and `LightDirection` say. The picture is as many pixels as the quad covers of the window, and at most 2,048 a side.

- A client is told no camera. So the server keeps the `CFrame` and `FieldOfView` of each frame's `CurrentCamera` in two hidden properties of the frame, `CameraCFrame` and `CameraFieldOfView`, which cross as any do; `keep_viewport_cameras` in the simulation does it each step. A camera that is there on the client counts before them.
- Joints and `Animator`s in a `WorldModel` place its parts, as `crates/rig` does those in `Workspace`. No physics looks at them, so `crates/rig` places what is welded there too (`welds.rs`): a part goes with the one a joint moves, else with an anchored one, and a weld moves no anchored part. A `WeldConstraint` holds its parts as they were at the first step it is there, and anew when a script sets a part's `Position` or its turn.
- It is drawn again only when what it shows, its light, its camera or its size is another.

**Proposed:** its light is the ambient plus the light by the angle it falls at, as numbers of linear light with no tone curve and no shadow; `LightDirection` is the way the light goes; neon shows its own colour.

A `VideoFrame` draws the picture `core::video::Pictures` has for it: see [video](video.md).

## Style sheets

`sheets.rs` reads each `StyleSheet` a `StyleLink` names, with those it derives from, and `wardrobe.rs` dresses what is beside or under the link. A dressed object keeps its own properties in the tree; what the rules say is laid over them as they are read (`DataModel::read_styled`), so layout, painting and input know nothing of styles.

- **What a selector says.** `Class`, `.Tag`, `#Name`, `:State` of the `GuiState`, `@Query`, several of them together, `>` for a child, `>>` for anything within, `::Class` for a component that only the style gives, and commas between several. One that cannot be read says so in `SelectorError` and matches nothing.
- **Which counts.** The rule with the greater `Priority`, then the later. What a sheet derives from counts less than its own rules.
- **Tokens.** A value that is the text `$Name` is that attribute of the rule, the rules it is in, the sheet a link names, or those that sheet derives from, the first that has it. The attribute may be a `TweenInfo`, for a transition.
- **Queries.** A `StyleQuery` in a sheet holds while all its conditions do. The sizes are those of the object the query is asked of. What a player's device and settings are, `Gui::surroundings` is told by the host.
- **Transitions.** `ease.rs` changes what a style says of a property over the time its transition says, from what shows at that moment. Every rule that matches gives its transitions as it gives its values, so the one of a rule holds for what a rule in it says too. A property's own counts before the default, `*`. `RepeatCount` and `Reverses` are ignored. What a style says of something the first time is there at once.
- `Gui::styled` gives a property with its style, for `GetStyled`.
- A change to a sheet dresses everything again; a change to an object, its name, tags, state or place in the tree, that object and what is in it.

**As files store them.** Studio was seen to save these as binary strings, little-endian, and `kept.rs` in `crates/classdata` reads and writes them so. A **value** is a type byte and its bytes, as in the publicly described format of attributes, with two types that format's description lacks. A **list** is a `u32` count, then for each a `u32` length, that many bytes of name, and a value.

| Property | Holds |
|---|---|
| `Path2D.PropertiesSerialize` | A `u32` count, then that many values of type `0x23`, with no names |
| `StyleQuery.ConditionsSerialize` | A list by the names of the conditions. An enum is type `0x15`: its enum's name, then the item's number as a `u32` |
| `StyleRule.PropertiesSerialize` | A list by the names of properties; a token is text |
| `StyleRule.PropertyTransitionsSerialize` | A `u16` of 2, then a list by the names of properties, with the default as `*` |

| Type | Bytes |
|---|---|
| `0x23`, `Path2DControlPoint` | 48: the position, the left and the right tangent, each a `UDim2` as four numbers, `f32` scale and `i32` offset across, then down. A tangent not given is zeros |
| `0x24`, `TweenInfo` | 21: `f32` time, `f32` delay, `i32` repeat count, `u32` easing style, `u32` easing direction, a byte for `Reverses` |

An attribute may be of either type too. The file reader has no such types, so the loader puts attributes of them in a property of our own beside `Attributes`, `AttributesMore`, as a list. `SetAttribute` and its kin read and write both as one.

**Proposed:** a transition leaves a boolean and an enum to change at once, as there is nothing between two; a rule in a rule goes on from it where it begins with a state, a query or `::`, and else is for what is within what the outer one matches; an object's own value counts before a style's only where it is not the class's default, so a script that sets the default itself is overruled, as the tree does not know that it did; and where a size a query goes by depends on what the query says, the layout is tried at most 4 times.

## Painting

`GuiPainter::paint` gives the renderer one `GuiLayer` for each layer that shows. The shapes of a layer are kept until something in it looks different, so an interface at rest costs about 0.01 ms a frame. A layer that changed is painted whole: about 0.15 ms for the GUI place's gallery, and 2.7 ms for a layer of 3,000 labels. Letters lie in an atlas that starts 1024 pixels square and grows to 4096; when that is full it is started again with the letters that show.

Images come through the same `ImageFeed` as a part's. A layer that shows an image not here yet is painted again when it comes.

## Input

Each event goes to the interface first, to the objects under the pointer from the uppermost down. How far it goes, and whether the game still gets it, is as measured in Studio, and differs between the mouse and a finger. What the interface takes is **sunk**: it still reaches `UserInputService`, with `gameProcessedEvent` true, and presses nothing in the world.

| The uppermost object | The first mouse button | The other buttons | A finger |
|---|---|---|---|
| A button, `Active` | Stops | Stops | Stops |
| A button, `Active` off, `Modal` or not | Stops | Stops | Goes on |
| A `TextBox`, `Active` | Stops | Shuts | Stops |
| A `TextBox`, `Active` off | Stops | Goes on | Goes on |
| Anything else, `Active` | Shuts | Shuts | Stops |
| Anything else, `Active` off | Goes on | Goes on | Goes on |

- **Stops:** the object is told, and nothing under it. Sunk.
- **Shuts:** what is under it in the same layer is told too, and a button there is clicked or a `TextBox` typed in; the layers below are not. Sunk. So an `Active` backdrop of a dialog keeps clicks from the world and from other `ScreenGui`s, and not from the buttons behind it in its own.
- **Goes on:** to what is under it, in any layer, and to the game.
- An object with `Interactable` off, and all in it, is as if it were not there, for every event.
- A `ScrollingFrame`, a button and a `TextBox` are `Active` unless set otherwise; a frame, a label and an image are not.
- On a `SurfaceGui` what would shut a layer takes nothing: a press on an `Active` frame there is the world's too. A `BillboardGui` is as a `ScreenGui`.

What is told:

- Movement shuts at what is `Active`, and at the `TextBox` being typed in, and stops at nothing. `MouseEnter`, `MouseLeave`, `MouseMoved` and `InputChanged` reach all it comes to. The pointer coming and going also fires `InputBegan` and `InputEnded` with `MouseMovement`.
- A press fires `MouseButton1Down`, then `InputBegan` on all it comes to. Coming up on the same button, it fires `MouseButton1Click`, `MouseButton1Up` and, if the button is `Active`, `Activated`; then `InputEnded`. The second button fires `MouseButton2Click`, `SecondaryActivated` and `MouseButton2Up`, whatever `Active`.
- `InputEnded` for a button goes to what was told of the press, wherever the pointer is by then, or to what is under the pointer if nothing was. Whether the release is sunk goes by where it is, so a press on a button let go of over the world ends with `gameProcessedEvent` false. The end of a drag, of a hold on a scroll bar and of a press on the engine's own interface is always sunk (**Proposed** for the last, which was not measured).
- The wheel stops at the uppermost `ScrollingFrame` with `ScrollingEnabled`, and goes through buttons and text boxes to it. One with no room leaves it to what it is in, and not to what is under it. It scrolls by 100 pixels a notch, down before across. It turns a `UIPageLayout` too. Anything `Active` shuts. The thumb can be dragged.
- A press on a layer in the world goes along the camera's ray. What physics holds hides it when it is nearer, unless `AlwaysOnTop`. Only a layer whose `Active` is on takes input.
- The engine's own interface, in `CoreGui`, is in layers above the game's, and its panels are `Active`: no press on them comes to the game's interface or to the world.
- **`InputSink`** stops presses alone at an object, or the wheel and movement too. **Proposed:** it is built as its documentation says. In Studio it stopped nothing, neither in a new place nor in one saved with `InputSinkEnabled` 2.
- Clicks on one button within half a second of each other are counted, for the second value of `Activated`.
- Holding a finger fires `SecondaryActivated`.
- With a tool in hand, a click on a `SurfaceGui` further from the character than its `ToolPunchThroughDistance` is the tool's.
- After each frame the pointer is looked at again, so a dialog that opened under a pointer at rest is noticed.
- While the camera holds the mouse, the interface has no pointer. A `Modal` button that shows frees it.

- A finger clicks every button it comes to, so one with `Active` off and the one under it both. `MouseButton1Down` and `MouseButton1Up` go to the uppermost button alone, through an `Active` frame in its layer and through any `TextBox`, as in Studio. One on a `ScrollingFrame` or a `UIPageLayout` that moves more than 10 pixels scrolls it instead and presses nothing, and the canvas glides on when it leaves. Where `ElasticBehavior` lets it, the canvas follows a finger past its end by less and less and springs back. Each finger is followed by itself.

Positions a script is given, `InputObject.Position` and the numbers of the mouse signals, count from below the top bar, as `AbsolutePosition` does. `UserInputService:GetMouseLocation` counts from the window's corner.

## Dragging

`drag.rs` moves what has a `UIDragDetector`, or `Draggable` set. A press takes hold of the uppermost object under it that can be dragged and that nothing keeps it from; the object then follows the pointer wherever it goes until it is let go. What keeps a press from it is not what [sinks the press](#input), and is as in Studio:

| Over what is dragged, beside it or in it | The mouse | A finger |
|---|---|---|
| A button or a `TextBox`, `Active` | Stopped | Stopped |
| The same with `Active` off, `Modal` or not | Stopped | Drags |
| Anything else, `Active` | Drags; stopped if it is in a layer above | Stopped |
| Anything else with `Active` off | Drags | Drags |
| Anything with `Interactable` off | Drags | Drags |

- `InputSink` stops no drag. An object with `Interactable` off is not dragged itself, and `Draggable` does nothing on one whose `Active` is off.
- The press is sunk once something is dragged. `InputBegan` still goes only as far as the press reaches.

- `DragStyle` is a plane, a line along `DragAxis`, a turn about the object's middle, or a script's. `DragSpace` and `ReferenceUIInstance` say in which axes, and `ResponseStyle` whether the pixels or the scale of `Position` change, or nothing but `DragUDim2` and `DragRotation`, for a script to use.
- `BoundingUI` keeps the object in another: all of it, or the point it is held by, as `BoundingBehavior` says. `Automatic` is all of it once it has been wholly inside.
- With a gamepad or keys the selected object is moved by `push_choice`, at `SelectionModeDragSpeed` and `SelectionModeRotateSpeed`.
- A detector with functions of a script's is handed over as a `Proposal` before each move: `take_proposals`, and `make_proposed` with what the script made of it. A function that waits gives nothing (**Proposed**).
- A finger on something that is dragged does not scroll what it is in. A finger on a `ScrollingFrame` that has room to scroll does not drag what is under or round it, whatever its `Active`.

**Proposed:** the limits, `MinDragTranslation` and its kin, are of all the drags together, from where the object was made.

## The selection

`GuiService.SelectedObject` is what a gamepad's d-pad and left stick, the arrow keys and W, A, S and D, move about. The right stick scrolls. `ButtonSelect` or the backslash key begins it and ends it.

- The next object is the one `NextSelectionUp` and its like name, or else the nearest `Selectable` one that way, by its distance along and across. A `SelectionGroup` whose `SelectionBehavior` that way is `Stop` keeps the selection in.
- A stick that is held moves it again after 0.4 seconds and then every 0.12.
- A, the right trigger or Enter presses what is selected. What is selected is scrolled into view.
- While something is selected the stick and the buttons that move it are sunk, so the character stays.

**Proposed:** the distance and the times.

## The gamepad's pointer

`GamepadService:EnableGamepadCursor` puts a pointer in the middle of the object it is given, or of the screen. The left stick moves it by the square of its push, up to 900 pixels a second, A presses as the first mouse button does, and the right stick scrolls. With `StarterGui.VirtualCursorMode` `Enabled`, `ButtonSelect` turns it on and off in place of the selection. A move of the mouse itself ends it. The interface takes it for the mouse; `DefaultSelection` draws it.

**Proposed:** all of this but the methods.

## Ads

No service here has an ad to give. An `AdGui` in `Workspace` shows its `FallbackImage` over the `Face` of its part, by a `SurfaceGui` of the client's own in `CoreGui`, and one without shows nothing. **Proposed.**

## The way a screen is held

`PlayerGui.ScreenOrientation` follows `StarterGui`'s until a script sets it. A browser page asks for portrait or landscape of a phone while it fills the screen, the only time a browser allows it, and the Android app always; both for `Sensor` do as [the project's `landscape`](core-menu.md#in-a-browser) says. **Proposed:** the three landscape items ask for the same.

## Typing

A `TextBox` takes the focus when pressed, when tapped, or by `CaptureFocus`, and loses it by a press elsewhere, Enter in a single-line box, Escape or `ReleaseFocus`. While it has it every key is sunk, and the default controls and camera ignore the keyboard.

- Letters come as `InputEvent::Text`, one character at a time, as the system's keyboard layout makes them; keys such as the arrows come as `KeyDown`, repeated when held.
- The arrows, Home and End move the caret; Shift selects; Control moves by words, and with A, C, X and V selects all, copies, cuts and pastes. See [the clipboard](#the-clipboard).
- `CursorPosition` and `SelectionStart` are byte positions from 1, and -1 with no focus or no selection.
- A single-line box scrolls sideways to keep the caret in view.
- `ClearTextOnFocus` clears the text of a box with `TextEditable` off too, as the public documentation has it.

### What the host serves

`Gui` holds the state of typing, and a host serves it, natively and in a browser alike. After each frame it reads `Gui::entry()`: the box, its caret in the window, the keyboard it asks for, and a `session` that changes when the box took or dropped what was being composed. What the system does to the text, other than by keys, it hands over with `Gui::hand(Edit)`: `Compose`, `Commit`, `Paste`, `Cut`, `Select` or, for a finger that stays, `Word`; or `Whole` where the system keeps the text itself, as on [Android](android-player.md#typing); `typed_text` then says what it is to be told. That returns an `InputEvent` to push, so an edit keeps its place among the keys.

**Proposed:** that event is `InputEvent::EDIT`, a `Text` of a character that is no text, so nothing between the host and the interface has to know of it.

### The clipboard

A host gives `Gui::clipboard`. The native player's is the system's, through `arboard` or [Android's own](android-player.md#copying-and-pasting); a hidden run's is the interface's own, so that a test leaves the system's alone. In a browser it is none: the page's own `copy`, `cut` and `paste` events carry the text, so nothing asks for permission, and Command works on a Mac.

- **Proposed:** in a single-line box each line break of what is pasted becomes a space, and one at the end is dropped, as Chrome does.
- Tabs stay, and other control characters are dropped.
- What is copied from a box for a password is marked as a secret, which keeps it out of Windows' clipboard history and cloud, and out of what Android shows.

### Input methods

What an input method composes is drawn at the caret with a line under it, thicker under the part being chosen, and is not in `Text` until it is done. The keys it uses reach neither the box nor scripts. Its window of candidates opens at the caret.

**Proposed:** leaving the box, or pressing in it, keeps what was composed so far as text.

### The on-screen keyboard

It comes up when a finger taps a box, and again when it taps the box being typed in. In a browser it is the [phone's](browser-client.md#input), and natively that of Windows or [Android](android-player.md#typing); a Linux desktop brings its own up. Putting it away on a computer leaves the box as it is.

- `TextInputType` and `ReturnKeyType` pick the keyboard in a browser and on Android. A game's scripts cannot set either in Roblox. Windows gives no such choice. What is typed as a password is drawn as it is.
- `ReturnPressedFromOnScreenKeyboard` fires for Return while the keyboard is up, before `FocusLost`. Return on a real keyboard at that time cannot be told from it.
- **Proposed:** `ShowNativeInput` is kept and changes nothing: the system's keyboard comes up either way, and what is typed shows in the box.

## Tests

- `crates/gui/tests` holds layout, hits and sinking, with no window and no Luau.
- `crates/gui/tests/all/drag.rs` holds dragging, and `sheets.rs` beside it style sheets.
- `crates/simulation/tests/all/viewports.rs` holds that a viewport's camera and rig reach a client.
- `crates/scene/tests/all/gui.rs` holds what is painted, and that what is unchanged is not painted again.
- `crates/gui/tests/all/typing.rs` holds the clipboard, composing and the on-screen keyboard; `crates/player/src/machine/typing.rs` what the native host does for them. `scripts/typing-check.mjs`, a part of `check-web.sh`, holds the page's side in headless Chrome over a client that only writes down what it is told.
- `crates/player/src/tests/gui.rs` opens the GUI place as the player does and works every page: clicks, dragging, typing, scrolling, a dialog, tweens, respawning, and a button on a part. `viewports_place.rs` beside it does the viewports place.
