# Click and prompt objects

Part of the [feature index](index.md). How they work is in the [design](../design/interaction.md); [the interaction place](../interaction-place.md) has a station for each. They work alike with one player and with many, on the native client and in the browser. Each signal fires on the player's own client and on the server.

## `ClickDetector`

| Member | Status | Note |
|---|---|---|
| `MaxActivationDistance` | Built | From the character to the nearest point of the part; 0 turns it off |
| `CursorIcon`, `CursorIconContent` | Built | A hand of our own drawing when empty |
| `MouseClick`, `RightMouseClick`, `mouseClick` | Built | By mouse, by a tap, and by a gamepad's right trigger or A at the middle of the window |
| `MouseHoverEnter`, `MouseHoverLeave` | Built | |
| In a part, a model or a folder | Built | The nearest one above the part pressed answers |

## `ProximityPrompt`

| Member | Status | Note |
|---|---|---|
| `ActionText`, `ObjectText`, `UIOffset` | Built | On a card drawn as Studio's looks |
| `AutoLocalize`, `RootLocalizationTable` | Built | |
| `KeyboardKeyCode`, `GamepadKeyCode` | Built | The card shows the key, the gamepad's button or a finger, by `PreferredInput` |
| `ClickablePrompt` | Built | The card is pressed with the mouse or a finger |
| `HoldDuration` | Built | A ring fills meanwhile. The server times it too |
| `MaxActivationDistance`, `MaxIndicatorDistance` | Built | |
| `RequiresLineOfSight` | Built | From the camera, past the player's own character |
| `Exclusivity` | Built | `OnePerButton`, `OneGlobally`, `AlwaysShow` |
| `Style` | Built | With `Custom` nothing is drawn, and the signals say when to |
| `Enabled` | Built | |
| `InputHoldBegin`, `InputHoldEnd` | Built | |
| `Triggered`, `TriggerEnded`, `PromptButtonHoldBegan`, `PromptButtonHoldEnded` | Built | |
| `PromptShown`, `PromptHidden`, `IndicatorShown`, `IndicatorHidden` | Built | On the client alone, as documented |

## `ProximityPromptService`

| Member | Status | Note |
|---|---|---|
| `Enabled`, `MaxPromptsVisible`, `MaxIndicatorsVisible` | Built | |
| `PromptTriggered`, `PromptTriggerEnded`, `PromptButtonHoldBegan`, `PromptButtonHoldEnded`, `PromptShown`, `PromptHidden`, `IndicatorShown`, `IndicatorHidden` | Built | |

## `DragDetector`

It is a `ClickDetector`, with all of the above: a press that moves nothing is a click.

| Member | Status | Note |
|---|---|---|
| `DragStyle` | Built | Every item. `Scriptable` moves nothing until a function is given |
| `ResponseStyle` | Built | `Geometric`, `Physical` and `Custom` |
| `Axis`, `SecondaryAxis`, `Orientation`, `ReferenceInstance` | Built | |
| `WorldAxis`, `WorldSecondaryAxis` | Built | Setting one turns `Orientation` |
| `MinDragTranslation`, `MaxDragTranslation`, `MinDragAngle`, `MaxDragAngle` | Built | A least above the most is no limit |
| `MaxForce`, `MaxTorque`, `Responsiveness`, `ApplyAtCenterOfMass` | Built | Of the physical response |
| `TrackballRadialPullFactor`, `TrackballRollFactor` | Built | |
| `KeyboardModeSwitchKeyCode`, `GamepadModeSwitchKeyCode` | Built | Held, they choose the other way of `TranslatePlaneOrLine` and `TranslateLineOrPlane` |
| `VRSwitchKeyCode` | Kept | There is no headset |
| `DragFrame` | Built | |
| `RunLocally` | Built | The server is told nothing |
| `PermissionPolicy` | Built | |
| `Enabled`, `ActivatedCursorIcon`, `ActivatedCursorIconContent` | Built | |
| `AddConstraintFunction`, `SetDragStyleFunction`, `SetPermissionPolicyFunction`, `GetReferenceFrame`, `RestartDrag` | Built | |
| `DragStart`, `DragContinue`, `DragEnd` | Built | The frame of a headset's hand is nil |
| Touch and gamepads | Built | A finger drags; a gamepad holds its button with the pointer at the middle of the window |
