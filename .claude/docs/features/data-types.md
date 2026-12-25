# Data types

The detail of the data types row of the [feature list](index.md). How values are held is in [values and class data](../design/values-and-class-data.md).

Every type listed is Built: its constructors, properties, methods, operators and `tostring`. None of the `tostring` forms but those of vectors, frames and colours has been compared with Studio; [to verify](../design/to-verify.md) lists the guesses.

| Type | Constructors | Methods and constants |
|---|---|---|
| `Vector3` | `new`, `FromNormalId`, `FromAxis` | `Magnitude`, `Unit`, `Abs`, `Ceil`, `Floor`, `Sign`, `Cross`, `Dot`, `Angle`, `FuzzyEq`, `Lerp`, `Max`, `Min`; `zero`, `one`, `xAxis`, `yAxis`, `zAxis` |
| `Vector2` | `new` | The same without `FromNormalId`; `Cross` and `Angle` give numbers |
| `Vector3int16`, `Vector2int16` | `new` | Arithmetic wraps at 16 bits |
| `CFrame` | `new`, `lookAt`, `lookAlong`, `fromRotationBetweenVectors`, `fromEulerAngles`, `fromEulerAnglesXYZ`, `fromEulerAnglesYXZ`, `Angles`, `fromOrientation`, `fromAxisAngle`, `fromMatrix` | `Position`, `Rotation`, the axis and column vectors, `Inverse`, `Lerp`, `Orthonormalize`, the six `To…Space` methods, `GetComponents`, `ToEulerAngles`, `ToEulerAnglesXYZ`, `ToEulerAnglesYXZ`, `ToOrientation`, `ToAxisAngle`, `AngleBetween`, `FuzzyEq`; `identity` |
| `Color3` | `new`, `fromRGB`, `fromHSV`, `fromHex` | `Lerp`, `ToHSV`, `ToHex` |
| `BrickColor` | `new`, `palette`, `random`, `White` and the other named colours | `Number`, `Name`, `Color`, `r`, `g`, `b` |
| `UDim`, `UDim2` | `new`, `fromScale`, `fromOffset` | `Lerp` |
| `Rect`, `NumberRange`, `NumberSequence`, `NumberSequenceKeypoint`, `ColorSequence`, `ColorSequenceKeypoint` | `new` | |
| `Region3`, `Region3int16` | `new` | `CFrame`, `Size`, `ExpandToGrid`; `Min`, `Max` |
| `Ray` | `new` | `Unit`, `ClosestPoint`, `Distance` |
| `Axes`, `Faces` | `new` | One flag for each axis and face |
| `Font` | `new`, `fromEnum`, `fromName`, `fromId` | `Bold` |
| `TweenInfo` | `new` | |
| `PhysicalProperties` | `new` from numbers or a material | Crosses with a part's `CustomPhysicalProperties`; `CurrentPhysicalProperties` gives one |
| `RaycastParams`, `OverlapParams` | `new` | `AddToFilter`. What each property does is in [physics](physics.md) |
| `Random` | `new` | `NextInteger`, `NextNumber`, `NextUnitVector`, `Shuffle`, `Clone` |
| `DateTime` | `now`, `fromUnixTimestamp`, `fromUnixTimestampMillis`, `fromUniversalTime`, `fromLocalTime`, `fromIsoDate` | `ToUniversalTime`, `ToLocalTime`, `ToIsoDate`, `FormatUniversalTime`, `FormatLocalTime` |
| `Content` | `fromUri`, `fromAssetId`, `fromObject` | `none`. One of an [`EditableImage`](parts.md#editableimage) is taken wherever an image is |
| `PathWaypoint`, `FloatCurveKey`, `RotationCurveKey`, `ValueCurveKey`, `Path2DControlPoint` | `new` | |
| `SecurityCapabilities` | `new`, `fromCurrent`, `Add`, `Remove`, `Contains`; written as the names of what it holds | `ReflectionService` goes by it. On an instance it is kept, and holds no script back |
| `Secret` | `HttpService:GetSecret` | `AddPrefix`, `AddSuffix`. It never shows what it holds |
| `Enum`, `Enums`, `EnumItem` | | `GetEnums`, `GetEnumItems`, `FromName`, `FromValue`, `IsA`, `Name`, `Value`, `EnumType` |

- **`Random` gives its own numbers.** Roblox does not document its generator, so a seed gives a repeatable sequence here that is not the one it gives there. The generator is PCG32.
- **`DateTime` formats in 12 languages** (**Proposed**); any other locale reads as `en-us`.
- **Stored and sent.** Each type a property or an attribute can hold is kept, saved from the place file and crosses [replication](../design/client-and-server.md#the-messages).

Not here, because a running game does not meet them: `DockWidgetPluginGuiInfo` (plugins), `CatalogSearchParams` (Roblox's catalogue) and `SharedTable` (parallel Luau).
