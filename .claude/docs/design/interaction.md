# Click detectors, prompts and drags

Part of the [headless core design](../core-design.md): what a player reaches for in the world. `placewright-interact` does it all, over the tree, the [interface](gui.md) and whatever says which parts a ray meets. It runs no script: a function a script gave is a closure in `Functions`, called with nothing borrowed. `crates/script/src/interface/reaching.rs` is the binding: the signals' names, the methods, and the closures over a script's functions. One that fails or waits leaves a drag as it was, and one that was to say who may drag says no. Members are listed in [the feature's file](../features/interaction.md).

| File | Holds |
|---|---|
| `client.rs` | `Interact`: a client's frame of it, from the pointer, fingers, keys and pads |
| `reach.rs` | Which detector a part answers to, and how far a player is from it |
| `prompt.rs`, `prompt_look.rs` | Which prompts show and how one is held; the default card |
| `drag.rs`, `motion.rs` | A drag, its limits, functions and response; where a cursor puts a thing for each style |
| `server.rs` | `step`: what each side does after a step of the simulation |

## Between the sides

The client works out what the player does, fires the signals there and says a [word](client-and-server.md#words) to the server, which checks it and fires them there. The server takes no client's word for reach: a player must be within `MaxActivationDistance` and 10 studs more, for the way both moved meanwhile; a prompt must have been held for its `HoldDuration` less half a second; the detector of a part is worked out again; and `PermissionPolicy` is asked there. `Interact` runs in `Client`, and `step` in the simulation's own step, so one player and many go the same way.

## The pointer

A ray goes from the mouse, a finger or, with a gamepad, the middle of the window, unless the interface is under it. It passes over loose parts the player holds before its own hidden head. The first part it meets answers with the detector nearest above it, if the character is near enough: from its root part to the nearest point of the part's box. `MouseClick` fires as the button is let go over the detector it went down on.

## Prompts

A prompt is where its part, attachment or model is. Those within reach, before the camera and, if they ask, in its sight are taken by how near they are to the middle of the view: for `OnePerButton` one for each key, for `OneGlobally` one alone, for `AlwaysShow` all, up to `MaxPromptsVisible`. The card is a `BillboardGui` named `Prompt` in the client's `CoreGui`, so nothing of the game's holds it.

## Drags

A press on what has a `DragDetector` begins a drag at once. Each frame the cursor's ray and the camera's frame give where the pivot goes, by the style; then the limits, along the axes of the frame of reference: that of `ReferenceInstance`, or the pivot as the drag began; then each constraint function, the lowest priority first. `DragFrame` is set to what comes of it.

- **Geometric** sets the pivot. A loose part is anchored for as long as the drag lasts.
- **Physical** pulls a loose part's assembly by the point held, or its centre with `ApplyAtCenterOfMass`, at a speed `Responsiveness` sets, with up to `MaxForce` and `MaxTorque`. An anchored part is moved as with the geometric.
- **Custom** moves nothing.

Unless `RunLocally` is set the server drags too, from the same cursor, and what it moves replicates; the client moves its own copy meanwhile, so the player sees no delay.

**Proposed:** the click on letting go; a click of a `DragDetector` only when the pointer moved 5 pixels at most; a disabled `DragDetector` is passed over; one player at a time to a detector; the slack of 10 studs and half a second; prompts chosen by the angle to the camera; a permission function that is not given allows, and so does that of a script that was stopped; the physical response of an anchored part; the hand of our own; and cards that do not fade. What of these Studio may do otherwise is in [to verify](to-verify.md).
