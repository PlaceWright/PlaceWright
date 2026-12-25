# Input

The detail of the Input row and of the Touch and gamepad controls row of the [feature list](index.md). How it is built is in [input and the camera](../design/input-and-camera.md), [client scripts](../design/client-scripts.md) for the default controls, and [the browser client](../design/browser-client.md#input).

Each line is Built, Partial or Not built, as in the feature list. A line marked Platform needs a headset, a menu or an account that a game of its own does not have, and gives what its note says. None of it has been compared with Studio; [what to verify](../design/to-verify.md) lists the guesses.

## UserInputService

| Member | Status | Note |
|---|---|---|
| `InputBegan`, `InputChanged`, `InputEnded` | Built | Keyboard, mouse, touch, gamepads and sensors |
| `KeyboardEnabled`, `MouseEnabled`, `TouchEnabled`, `TouchScreenEnabled`, `GamepadEnabled`, `AccelerometerEnabled`, `GyroscopeEnabled` | Built | A browser cannot say whether a phone has a keyboard: it has one from its first key on |
| `PreferredInput` | Built | |
| `GetLastInputType`, `LastInputTypeChanged` | Built | |
| `IsKeyDown`, `GetKeysPressed`, `IsMouseButtonPressed`, `GetMouseButtonsPressed` | Built | |
| `GetMouseLocation`, `GetMouseDelta`, `MouseDeltaSensitivity` | Built | |
| `MouseBehavior`, `MouseIconEnabled` | Built | The arrow does not show under `LockCenter`; a `MouseIcon` does. A browser holds the mouse only once the player has clicked or pressed a key, and lets it go at Escape |
| `MouseIcon`, `MouseIconContent` | Built | An image from the pack, drawn by its middle at its own size. The one is a view of the other |
| `ModalEnabled` | Built | Hides the touch controls |
| `JumpRequest`, `WindowFocused`, `WindowFocusReleased` | Built | |
| `GetStringForKeyCode` | Partial | Keys are named as on a US keyboard; buttons as the gamepad prints them |
| `GetImageForKeyCode` | Built | [Our own pictures](../design/input-and-camera.md#pictures-of-buttons), for gamepad and mouse buttons |
| `TouchStarted`, `TouchMoved`, `TouchEnded` | Built | |
| `TouchTap`, `TouchTapInWorld`, `TouchLongPress`, `TouchPan`, `TouchPinch`, `TouchRotate`, `TouchSwipe`, `TouchDrag` | Built | |
| `PointerAction` | Partial | The wheel, and a pinch on a trackpad. A browser and Windows give a trackpad's pan as a wheel |
| `GamepadConnected`, `GamepadDisconnected`, `GetConnectedGamepads`, `GetGamepadConnected` | Built | Eight at once; a browser gives four |
| `GetGamepadState`, `GetSupportedGamepadKeyCodes`, `GamepadSupports`, `IsGamepadButtonDown` | Built | |
| `GetNavigationGamepads`, `IsNavigationGamepad`, `SetNavigationGamepad` | Built | |
| `GetDeviceAcceleration`, `GetDeviceGravity`, `GetDeviceRotation` and their three `Changed` events | Partial | From a browser on a phone. An iPhone tells only a page that has asked the player, which ours does not. A desktop has no sensors |
| `OnScreenKeyboardVisible`, `OnScreenKeyboardPosition`, `OnScreenKeyboardSize` | Built | In a browser and on Windows; a Linux desktop does not tell |
| `GetFocusedTextBox`, `TextBoxFocused`, `TextBoxFocusReleased` | Built | |
| `VREnabled`, `UserHeadCFrame`, `GetUserCFrame`, `UserCFrameChanged`, `RecenterUserHeadCFrame` | Platform | There is no headset: false, no turn, and the event never fires |

## InputObject

| Member | Status | Note |
|---|---|---|
| `UserInputType`, `UserInputState`, `KeyCode`, `Position`, `Delta` | Built | One object for a finger from its beginning to its end |
| `IsModifierKeyDown` | Built | |
| Every `KeyCode` of a keyboard and a gamepad | Built | The ones for a mouse in input bindings too |
| Every `UserInputType` | Built | `Focus`, `TextInput` and `InputMethod` are named and never come |

## ContextActionService

| Member | Status | Note |
|---|---|---|
| `BindAction`, `BindActionAtPriority`, `UnbindAction`, `UnbindAllActions` | Built | `Pass` and `Sink`, `Cancel` when unbound while held |
| `BindActivate`, `UnbindActivate` | Built | |
| `GetBoundActionInfo`, `GetAllBoundActionInfo` | Built | |
| Touch buttons: `GetButton`, `SetTitle`, `SetImage`, `SetPosition`, `SetDescription` | Built | No description is shown |
| `GetCurrentLocalToolIcon`, `LocalToolEquipped`, `LocalToolUnequipped` | Built | |
| `Enum.PlayerActions` | Built | The default controls bind them, so a place can take them |

## Input Action System

| Member | Status | Note |
|---|---|---|
| `InputContext`: `Enabled`, `Priority`, `Sink` | Built | |
| `InputAction`: `Type`, `Enabled`, `Pressed`, `Released`, `StateChanged`, `GetState`, `Fire`, `PreferredBinding` | Built | |
| `InputBinding`: `KeyCode`, the direction keys, `UIButton`, `UIModifier`, `PrimaryModifier`, `SecondaryModifier`, `PointerIndex` | Built | |
| `InputBinding`: `Scale`, `ResponseCurve`, `Deadzone`, `ClampMagnitudeToOne`, `PressedThreshold`, `ReleasedThreshold` | Built | |
| `InputBinding`: the sensors' types, `Recalibrate` | Partial | Where there are sensors |

## Mouse

`Player:GetMouse`, and what `Tool.Equipped` passes.

| Member | Status | Note |
|---|---|---|
| `Hit`, `Origin`, `UnitRay`, `Target`, `TargetSurface`, `TargetFilter` | Built | |
| `X`, `Y`, `ViewSizeX`, `ViewSizeY`, `Icon` | Built | |
| `Button1Down`, `Button1Up`, `Button2Down`, `Button2Up`, `Move`, `Idle`, `WheelForward`, `WheelBackward`, `KeyDown`, `KeyUp` | Built | A tap is a click of the first button |
| `PluginMouse` | Platform | For plugins |

## HapticService and HapticEffect

| Member | Status | Note |
|---|---|---|
| `IsVibrationSupported`, `IsMotorSupported`, `GetMotor`, `SetMotor` | Built | The large and the small motor. Those in triggers cannot be reached and are said not to be supported |
| `HapticEffect`: `Type`, `Looped`, `Play`, `Stop`, `Ended`, `GetWaveformKeys`, `SetWaveformKeys` | Built | On gamepads; a phone does not shake |

## GamepadService

| Member | Status | Note |
|---|---|---|
| `EnableGamepadCursor`, `DisableGamepadCursor`, `GamepadCursorEnabled` | Built | The left stick moves a pointer over the interface, A presses and the right stick scrolls |
| `StarterGui.VirtualCursorMode` | Built | With `Enabled` the Select button brings the pointer in place of the selection |

## GuiService

| Member | Status | Note |
|---|---|---|
| `SelectedObject`, `Select`, `AutoSelectGuiEnabled`, `GuiNavigationEnabled` | Built | |
| `AddSelectionParent`, `AddSelectionTuple`, `RemoveSelectionGroup` | Built | |
| `TouchControlsEnabled` | Built | |
| `GetGuiInset`, `GetInsetArea`, `TopbarInset`, `ViewportDisplaySize` | Built | |
| `PreferredTransparency`, `PreferredTextSize`, `ReducedMotionEnabled` | Platform | There are no settings: 1, medium and false |
| `MenuIsOpen`, `MenuOpened`, `MenuClosed` | Built | Of the [core menu](../design/core-menu.md) |
| The emotes and inspect menus, `SendNotification` | Platform | There is no such menu: false, and nothing happens |
| `IsTenFootInterface` | Platform | False |

## The rest

| Member | Status | Note |
|---|---|---|
| `Player.Idled` | Built | After two minutes, and every 30 seconds from then on |
| `RunService:BindToRenderStep`, `UnbindFromRenderStep`, `PreRender`, `RenderStepped` | Built | |
| `VehicleSeat` pedals | Built | Keys, thumbstick, stick, and the triggers |

## The default controls

| Feature | Status | Note |
|---|---|---|
| Keyboard, gamepad, touch | Built | [What each does](../design/client-scripts.md#the-control-script) |
| `DevComputerMovementMode`, `DevTouchMovementMode`: every item | Built | |
| `ClickToMove` | Built | Walks the [path](pathfinding.md) to the place, and stays if there is none |
| `AutoJumpEnabled` | Built | On touch |
| `require(PlayerScripts.PlayerModule):GetControls()`: `Enable`, `Disable`, `GetMoveVector` | Built | No `GetCameras` |

A gamepad is used through `gilrs` on a desktop and the Gamepad API in a browser, where only one with the standard layout is heard.

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `PlayerMouse` | Built | What `Player:GetMouse` gives |
| `Controller`, `HumanoidController`, `VehicleController`, `SkateboardController`, `ControllerService` | Not built | The controls from before the default scripts |
| `VRService` | Not built | [What of it answers](platform.md#virtual-reality-and-voice) |
