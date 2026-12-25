# Camera

The detail of the Camera row of the [feature list](index.md). How it is built is in [input and the camera](../design/input-and-camera.md#the-camera) and, for the default camera, [client scripts](../design/client-scripts.md#the-camera-script).

Each line is Built, Partial or Not built, as in the feature list. A line marked Platform needs a headset, a menu or an account that a game of its own does not have, and gives what its note says. None of it has been compared with Studio; [what to verify](../design/to-verify.md) lists the guesses.

## Camera

| Member | Status | Note |
|---|---|---|
| `CFrame`, `Focus`, `ViewportSize`, `NearPlaneZ` | Built | |
| `FieldOfView`, `DiagonalFieldOfView`, `MaxAxisFieldOfView`, `FieldOfViewMode` | Built | Setting one works out the others |
| `CameraType` | Built | Every item, by [the camera script](../design/client-scripts.md#the-camera-script) |
| `CameraSubject` | Built | A `Humanoid`, a part or a seat. It cannot be nil |
| `HeadLocked`, `HeadScale`, `VRTiltAndRollEnabled` | Platform | Held: there is no headset |
| `ProjectionType`, `OrthographicMode`, `OrthographicSize` | Built | Everything is drawn along lines side by side, with the interface in the world, shadows and highlights. What is behind the camera does not show, nor what is over 10,000 studs before it; the sky is one colour, that of the way it looks |
| `ViewStretch` | Built | 0.5 to 2: things look that many times as wide, or as tall where the size of an orthographic picture is its width. **Proposed:** that 2 makes them wider and not narrower |
| `WorldToViewportPoint`, `WorldToScreenPoint`, `ViewportPointToRay`, `ScreenPointToRay` | Built | |
| `GetPartsObscuringTarget`, `GetLargestCutoffDistance` | Built | |
| `GetRenderCFrame`, `GetRoll`, `SetRoll` | Built | |
| `Interpolate`, `InterpolationFinished`, `PanUnits`, `TiltUnits`, `ZoomToExtents` | Built | |
| `GetPanSpeed`, `GetTiltSpeed`, `SetCameraPanMode` | Built | Deprecated, and as documented no longer work: 0, and nothing |
| `Workspace.CurrentCamera` | Built | One that is destroyed is replaced, and setting another removes the one before |

## The default camera

| Feature | Status | Note |
|---|---|---|
| `CameraMinZoomDistance`, `CameraMaxZoomDistance`, `CameraMode` | Built | The character fades from 2.5 studs and is gone at 1.5, with its clothes, its accessories and the images on it. What its hand holds stays, and so does its shadow. In first person the mouse is held at the middle and there is no arrow |
| Shift lock: `DevEnableMouseLock` | Built | The mouse is held at the middle, and a ring shows there in place of the arrow |
| `DevComputerCameraMode`, `DevTouchCameraMode` | Built | `Classic`, `Follow`, `Orbital` and `CameraToggle` |
| `DevCameraOcclusionMode` | Built | `Zoom` and `Invisicam` |
| `Humanoid.CameraOffset` | Built | |
| Mouse, keyboard, touch, trackpad and gamepad | Built | |
| Following a vehicle | Built | |
| `Player:GetCameraState` | Platform | It needs Server Authority |

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `ViewportCamera` | Built | A `Camera` that is saved and replicates |
| `PlayerViewService` | Not built | `GetDeviceCameraCFrame` |
