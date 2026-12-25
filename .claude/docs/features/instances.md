# Instances

The detail of the instances row of the [feature list](index.md): what `Instance`, `PVInstance`, `Model`, `DataModel`, `CollectionService` and the value objects give a script. How the tree works is in [the instance tree](../design/instance-tree.md).

Everything here is Built unless its note says otherwise. None of it has been compared with Studio but what the design file says was; what is a guess is in [to verify](../design/to-verify.md).

## `Instance`

| Member | Note |
|---|---|
| `Instance.new(class, parent)`, `Instance.fromExisting(instance)` | `fromExisting` copies the properties, attributes and tags, and no children |
| `Name`, `ClassName`, `Parent`, `Archivable` | A name longer than 100 characters is cut |
| `Capabilities`, `Sandboxed` | Kept, and do nothing |
| `FindFirstChild`, `FindFirstChildOfClass`, `FindFirstChildWhichIsA`, `FindFirstAncestor`, `FindFirstAncestorOfClass`, `FindFirstAncestorWhichIsA` | `FindFirstDescendant` raises, as on Roblox |
| `WaitForChild(name, timeout)` | Also resumes for a child that is renamed to the name |
| `GetChildren`, `GetDescendants`, `QueryDescendants(selector)` | Selectors by class, `.tag`, `#name`, `[property]`, `[$attribute]`, `:not`, `:has`, `:in-radius`, `>` and `>>` |
| `IsA`, `IsAncestorOf`, `IsDescendantOf`, `GetFullName`, `GetActor` | No `Actor` runs in parallel, so `GetActor` only finds the ancestor |
| `Clone`, `Destroy`, `ClearAllChildren`, `Remove` | |
| `AddTag`, `RemoveTag`, `HasTag`, `GetTags` | Tags load from place files and replicate |
| `GetAttribute`, `SetAttribute`, `GetAttributes`, `GetAttributeChangedSignal` | Of every type an attribute may have, `TweenInfo` and `Path2DControlPoint` among them |
| `GetPropertyChangedSignal`, `IsPropertyModified`, `ResetPropertyToDefault` | |
| `PredictionMode` | Reads `Automatic`, and is not set by a script. There is no Server Authority to foresee for |
| `UniqueId`, `GetDebugId` | Not for a game's scripts on Roblox either, only for its own and for plugins: they raise |
| `GetStyled`, `GetStyledPropertyChangedSignal` | No style sheet is applied, so they give the property itself |
| `Changed`, `ChildAdded`, `ChildRemoved`, `DescendantAdded`, `DescendantRemoving`, `AncestryChanged`, `AttributeChanged`, `Destroying`, `StyledPropertiesChanged` | |
| The older spellings: `children`, `getChildren`, `clone`, `destroy`, `remove`, `findFirstChild`, `isA`, `isDescendantOf`, `className`, `archivable`, `childAdded` | |

## `PVInstance` and `Model`

| Member | Note |
|---|---|
| `GetPivot`, `PivotTo`, `BasePart.PivotOffset`, `Model.WorldPivot`, `PrimaryPart` | A model moved many times does not drift apart |
| `MoveTo`, `TranslateBy` | `MoveTo` turns the model upright and lifts it until it is clear of parts and terrain |
| `GetBoundingBox`, `GetExtentsSize` | |
| `ScaleTo`, `GetScale` | Scales parts, attachments, joints, constraints, lights, effects and sounds. **Proposed:** a force grows with the fourth power of the scale and a torque with the fifth |
| `BreakJoints`, `MakeJoints` | A part has them too; see [physics](physics.md). A `Humanoid` that needs its neck dies when it is broken |
| `GetPrimaryPartCFrame`, `SetPrimaryPartCFrame`, `GetModelCFrame`, `GetModelSize`, `ResetOrientationToIdentity`, `SetIdentityOrientation`, `move`, `moveTo`, `breakJoints`, `makeJoints` | The older members |
| `AddPersistentPlayer`, `RemovePersistentPlayer`, `GetPersistentPlayers`, `ModelStreamingMode`, `LevelOfDetail` | They say when a model is [streamed](../design/streaming.md) and what is drawn in its place |

## `Workspace`

The queries are in [physics](physics.md#queries), the camera in [camera](camera.md) and the terrain in [terrain](terrain.md).

| Member | Note |
|---|---|
| `GetServerTimeNow` | The time on the server, which a client hears once a second, and which never goes back |
| `PersistentLoaded` | On the server as a player joins, after `PlayerAdded` and before the character; on a client just before `game.Loaded`. The whole place is sent, so the persistent models are there with the rest |
| `DistributedGameTime`, `GetNumAwakeParts`, `GetPhysicsThrottling`, `GetRealPhysicsFPS`, `PGSIsEnabled` | The simulation is never slowed below the game: 100 and 60 |
| `JoinToOutsiders`, `UnjoinFromOutsiders` | |

`Folder`, `Configuration` and `WorldModel` have no script members of their own here.

## `DataModel` and services

| Member | Note |
|---|---|
| `GetService`, `FindService`, `service`, `getService`, `ServiceAdded`, `ServiceRemoving` | |
| `Workspace`, `workspace`, `RunService`, `lighting` | |
| `Loaded`, `IsLoaded` | False only while a client's scripts in `ReplicatedFirst` start; see [loading](../design/remotes.md#loading) |
| `BindToClose`, `OnClose`, `Close` | See [the end of a game](../design/instance-tree.md#the-end-of-a-game) |
| `JobId` | A UUID for each running server, the same on its clients |
| `PlaceId`, `GameId` | The ids of the [project file](../packager.md); 0 without them |
| `PrivateServerId`, `PrivateServerOwnerId` | The id of a [reserved server](../design/teleports.md#which-server), empty elsewhere. No player owns a server: 0 |
| `CreatorId`, `PlaceVersion`, `CreatorType`, `MatchmakingType` | 0: a standalone game has no page these name. `CreatorType` and `MatchmakingType` read their defaults |
| `ItemChanged`, `GetMessage`, `GetRemoteBuildMode`, `IsGearTypeAllowed` | |
| `SavePlace` | Raises: a running game does not change its place file |
| `AllowedGearTypeChanged`, `ClientMemoryPressureChanged`, `GraphicsQualityChangeRequest`, `ServerLifecycleChanged`, `ServerLowMemoryWarning`, `ServerRestartScheduled` | Can be connected to and never fire |

## `CollectionService`

`AddTag`, `RemoveTag`, `HasTag`, `GetTags`, `GetTagged`, `GetAllTags`, `GetInstanceAddedSignal`, `GetInstanceRemovedSignal`, `TagAdded`, `TagRemoved`, `CreateCollection`, and the older `GetCollection`, `ItemAdded` and `ItemRemoved`. Only instances in the tree are tagged, as far as the lists and the signals go.

## Value objects

`BoolValue`, `BrickColorValue`, `CFrameValue`, `Color3Value`, `IntValue`, `NumberValue`, `ObjectValue`, `RayValue`, `StringValue`, `Vector3Value`, `IntConstrainedValue` and `DoubleConstrainedValue`. `Changed` gives the new value and fires for `Value` alone. A constrained value stays between `MinValue` and `MaxValue`.

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `Object`, `ServiceProvider`, `ValueBase` | Built | What instances, the root and the value objects are, for `IsA` |
| `BinaryStringValue` | Built | Kept. A script reads no `Value` of it, as on Roblox |
| `ProceduralModel`, `GeneratedFolder` | Not built | A model made by a script as the game is edited. What it had made when the place was saved is there; `Generator` makes nothing, and `ForceGeneration` and `WaitForGenerationAsync` are not there |
