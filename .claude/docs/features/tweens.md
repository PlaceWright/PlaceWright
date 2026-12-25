# Tweens

The detail of the Tweens row of the [feature list](index.md). How they work is in [tweens](../design/tweens.md).

| Member | State | Notes |
|---|---|---|
| `TweenService:Create` | Built | Of every type a tween takes but `Vector2int16` |
| `TweenService:GetValue` | Built | |
| `TweenService:SmoothDamp` | Built | Numbers, `Vector2`, `Vector3` and `CFrame`, as [Studio steps them](../design/tweens.md#smoothdamp) |
| `TweenInfo` | Built | Every easing style and direction, repeats, reversing and a delay |
| `Tween`: `Instance`, `TweenInfo` | Built | |
| `TweenBase`: `Play`, `Pause`, `Cancel`, `PlaybackState`, `Completed` | Built | |
| `GuiObject`: `TweenPosition`, `TweenSize`, `TweenSizeAndPosition` | Built | The older methods |
