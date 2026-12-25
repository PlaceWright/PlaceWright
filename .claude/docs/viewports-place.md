# The viewports place

`fixtures/places/15-viewports/Viewports.rbxlx` is the Baseplate with a board of 24 cells that show what the [GUI place](gui-place.md) does not: `ViewportFrame`, the types of a gradient, shadows, joins of a text's stroke, ready-made looks, a scroll bar's images, drag detectors and a style sheet. `placewright.toml` beside it makes the folder a project, and `assets/` holds the three images of the scroll bar, our own. There is no record of what Studio shows yet; [what to verify](design/to-verify.md) lists what one should settle.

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

Behind the board, in the world, `Workspace.Screen` has a `ViewportFrame` on a `SurfaceGui` and `Workspace.Post` one on a `BillboardGui`, with a clear background.

A `Path2D` is not in it: how a file holds its points is on no public page, so only a script can give it any.
