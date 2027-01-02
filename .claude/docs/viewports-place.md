# The viewports place

`fixtures/places/15-viewports/Viewports.rbxlx` is the Baseplate with a board of 31 cells that show what the [GUI place](gui-place.md) does not: `ViewportFrame`, the types of a gradient, shadows, joins of a text's stroke, ready-made looks, a scroll bar's images, drag detectors, a style sheet, videos and a path. `placewright.toml` beside it makes the folder a project, and `assets/` holds the three images of the scroll bar and the clip of the videos, our own. There is no record of what Studio shows yet; [what to verify](design/to-verify.md) lists what one should settle.

The board is `StarterGui.Board`, laid out for a window of 1600 by 900: a cell is a `Frame` named as below, with a `Caption` that says what it shows.

| Cells | Show |
|---|---|
| `Plain` | A `ViewportFrame` with its class's own light: a wooden crate, a ball, a neon post and a floor, from above |
| `Lit` | The same with an orange light from the left and a blue `Ambient` |
| `Mirror` | A ball of `Reflectance` 1 and a `Sky`: it mirrors the sky, which is not itself shown |
| `Tinted` | `ImageColor3`, `ImageTransparency` and a `UICorner` |
| `Turned` | `Rotation` 15 |
| `Moving` | What it shows is in a `WorldModel`, and a script takes the camera round it |
| `Radial`, `Conical`, `Elliptical` | `UIGradient.Type` |
| `Drop`, `Glow`, `Inset`, `WordShadow` | `UIShadow`: under a box, with a gradient in it, `Inset`, and on text with the `Contextual` mode |
| `JoinRound`, `JoinBevel`, `JoinMiter` | `UIStroke.LineJoinMode` on text |
| `FrameStyles`, `ButtonStyles` | Every `FrameStyle` but `Custom`, 1 to 6, and every `ButtonStyle` but `Custom`, 1 to 5 |
| `Scroll` | A `ScrollingFrame` whose bars have a `TopImage`, `MidImage` and `BottomImage` |
| `DragPlane`, `DragLine`, `DragTurn` | A `UIDragDetector` that moves its parent either way, along X alone, or turns it. The first two keep it in the dark area |
| `Styled` | A button with nothing of its own but the tag `Primary`. The sheet in `ReplicatedStorage` gives it its colour and text size, a corner and a stroke that are no instances, and another colour under the pointer; the colours are attributes of a second sheet it derives from |
| `Hide` | A button that hides the rest of the board and shows it again |
| `Video` | A `VideoFrame` that plays three seconds over and over, a ball that bounces to six notes. A click pauses it and plays it on |
| `Wired` | One `VideoPlayer`, `Tape`, wired to two `VideoDisplay`s and to an `AudioDeviceOutput`. `Whole` has the `ScaleType` `Fit`, so it has bars; `Round` has `Crop`, a colour and a `UICorner`. It shows its first picture until a click plays it; the next pauses it |
| `Switched` | Two players of the clip, `Slow` at a quarter of the speed, and one display. A click wires it to the other, the next to none, which leaves the background |
| `Ended` | A player that a click plays once. The caption tells of `DidEnd`, and the last picture stays |
| `Path` | A `Path2D` through three points with tangents |
| `Queried` | A button that a click makes wider and narrow again. A `StyleQuery` in it, `Wide`, holds from 120 pixels on, and the sheet then gives the button another colour |
| `Eased` | A button whose colour the sheet changes under the pointer, over half a second |

Behind the board, in the world, `Workspace.Screen` has a `ViewportFrame` on a `SurfaceGui` and `Workspace.Post` one on a `BillboardGui`, with a clear background. `Workspace.Television` has the clip on a `SurfaceGui`: it plays while the board is hidden, in place of the one there, and is heard from the part.

Studio knows the clip by no id of its own, so to see it there `Video` and the players are given an id of an uploaded copy.
