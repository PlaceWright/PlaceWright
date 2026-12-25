# The interaction place

`fixtures/places/17-interaction/Interaction.rbxlx` is the Baseplate, made larger, with rows of stations before the spawn, each under a sign that says what to do with it, and a chat with tabs. What a station's script changes needs the signals that [have no binding yet](features/interaction.md); what the engine shows and moves does not.

```
placewright-player fixtures/places/17-interaction/Interaction.rbxlx
```

| Where | Stations |
|---|---|
| `Workspace.Clicks`, 18 studs ahead | `Click` and `RightClick` change colour, `Hover` glows under the pointer, `Near` answers from 8 studs, `Off` has `MaxActivationDistance` 0 |
| `Workspace.Prompts`, 40 studs | `Press`, `Hold` for 1.5 seconds, `Keys` with F and a gamepad's X, `Hidden` behind a wall, `Always` and `Alone` for `Exclusivity`, `Custom` with a card a script draws |
| `Workspace.Drags`, 66 studs | `Line` with limits, `Plane`, `PlaneOrLine`, `LineOrPlane`, `View`, `Turn` with limits, `Ball`, `Best`: each `DragStyle` but `Scriptable` |
| `Workspace.Drags`, 88 studs | `Loose` and `Weak` with the physical response, `LooseGeometric`, `Own` with the custom one, `Grid` with a constraint function, `Nobody` whom no player may drag |
| `Workspace.Talk.Speaker`, left of the spawn | A part that speaks in a bubble when it is clicked |
| `TextChatService` | `Builders`, a channel with its own tab, and `/paint 10 20 30`, a command that colours the speaker |

`crates/player/src/tests/interaction_place.rs` clicks, presses and drags them, and types the command.
