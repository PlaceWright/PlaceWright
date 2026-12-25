# Characters

The detail of the Characters, Seats and vehicles, and Avatars rows of the [feature list](index.md). How they are built is in [the character](../design/character.md), [seats, tools and teams](../design/seats-tools-teams.md) and [appearance](../design/appearance.md).

Each line is Built, Partial or Not built, as in the feature list. A line marked Platform needs the platform's own services, which a game of its own does not have.

## Humanoid: movement

| Member | Status | Note |
|---|---|---|
| `Move`, `MoveDirection` | Built | |
| `MoveTo`, `MoveToFinished`, `WalkToPoint`, `WalkToPart` | Built | A straight line for 8 seconds at most; a part that moves is followed |
| `WalkSpeed`, `JumpPower`, `JumpHeight`, `UseJumpPower`, `Jump` | Built | |
| `HipHeight`, `MaxSlopeAngle`, `AutoRotate` | Built | |
| `AutoJumpEnabled` | Built | For a player on a touch screen with no keyboard, as documented |
| `FloorMaterial`, `RootPart` | Built | |
| `GetMoveVelocity`, `GetRelativeVelocityAtFloor` | Built | |
| `CameraOffset` | Built | The default camera reads it |
| `TargetPoint` | Built | Where the player last clicked or tapped with a tool in the hand. On that client only |
| `EvaluateStateMachine` | Built | Off, the character is left to physics, the script and a [`ControllerManager`](#controllers) |
| Climbing trusses and ladders | Built | A ladder is parts with gaps of 0.25 to 2.5 studs |
| Swimming | Built | In terrain water |
| Being carried | Built | By a floor that moves or a part with a velocity |

## Humanoid: states

| Member | Status | Note |
|---|---|---|
| `GetState`, `ChangeState`, `SetStateEnabled`, `GetStateEnabled`, `StateChanged`, `StateEnabledChanged` | Built | |
| `Running`, `RunningNoPhysics`, `Landed`, `Jumping`, `Freefall`, `Climbing`, `Swimming`, `Seated`, `Dead` | Built | |
| `FallingDown`, `Ragdoll`, `GettingUp`, `PlatformStanding`, `Physics` | Built | The body is let go and tips over. A character does not trip by itself |
| `Flying`, `StrafingNoPhysics` | Built | Only a script enters them |
| `Climbing`, `FallingDown`, `FreeFalling`, `GettingUp`, `Jumping`, `PlatformStanding`, `Ragdoll`, `Running`, `Seated`, `Strafing`, `Swimming` events | Built | |
| `Sit`, `PlatformStand`, `SeatPart` | Built | |

## Humanoid: health

| Member | Status | Note |
|---|---|---|
| `Health`, `MaxHealth`, `HealthChanged`, `TakeDamage`, `Died` | Built | |
| Healing | Built | A hundredth a second for a player's character, unless it holds a script named `Health` |
| `ForceField` | Built | In the character, its root part or a model around it |
| `RequiresNeck` | Built | |
| `BreakJointsOnDeath` | Built | Off, a player's R15 character goes [limp](../design/players.md#health-and-death); any other falls over whole |
| `GetCanCollideOnDeath` | Built | Gives the fallback it was asked with, as documented for a place with no avatar rules |

## Humanoid: name and health on the screen

| Member | Status | Note |
|---|---|---|
| `DisplayName`, `DisplayDistanceType`, `NameDisplayDistance`, `HealthDisplayDistance`, `HealthDisplayType` | Built | By [a default script](../design/client-scripts.md#names-and-health) |
| `NameOcclusion` | Built | By what is before the head |

## Humanoid: animation

| Member | Status | Note |
|---|---|---|
| `LoadAnimation`, `GetPlayingAnimationTracks` | Built | As the `Animator`'s, which is made if it is missing |
| `AnimationPlayed` | Built | |
| `PlayEmote`, `PlayEmoteAsync` | Built | An emote whose animation the game holds; another plays an empty track |

## Humanoid: tools and touch

| Member | Status | Note |
|---|---|---|
| `EquipTool`, `UnequipTools` | Built | [Tools](players.md#tools) |
| `Touched` | Built | See [touches](physics.md#touches) |

## Humanoid: looks

| Member | Status | Note |
|---|---|---|
| `AddAccessory`, `GetAccessories`, `RemoveAccessories` | Built | An accessory that is only parented to a character hangs too |
| `ApplyDescription`, `ApplyDescriptionReset` and their `Async` forms, `ApplyDescriptionFinished`, `GetAppliedDescription` | Built | See [descriptions](#humanoiddescription) |
| `AutomaticScalingEnabled` and the six scale values | Built | R15 only, as documented |
| `BuildRigFromAttachments`, `ReplaceBodyPartR15`, `GetBodyPartR15`, `GetLimb` | Built | |
| `RigType` | Built | R6 and R15, from a `StarterCharacter` or a made model |
| `CollisionType` | Not built | Held. Deprecated, and scripts may not write it; every character collides as `InnerBox` says, the same whatever it wears |
| `UsesAvatarCollider` | Built | False, as in a place with no avatar rules |
| `ApplyAvatarRulesAsync` | Platform | There are no avatar settings |
| `AddStatus`, `AddCustomStatus` and the rest of the statuses | Not built | Roblox calls them unfinished and says not to use them |

## What is worn

| Instance | Status | Note |
|---|---|---|
| `Accessory`, `Hat`, `AttachmentPoint` | Built | Held by a weld on the attachment of the same name |
| Layered clothing | Partial | [Fitted to the body](#layered-clothing) where the garment and the body have their cages |
| `BodyColors` | Built | |
| `Shirt`, `Pants`, `ShirtGraphic` | Built | Drawn from the classic template on blocky limbs. A limb that is a custom mesh shows none |
| `CharacterMesh` | Built | On an R6 body: its mesh with the overlay image, or else the base one |
| Faces | Built | A `Decal` on the head |
| Mood animations | Built | On a head that holds a `FaceControls` |
| Dynamic heads from a mesh file, makeup | Not built | |

## Layered clothing

How a garment is fitted is in [appearance](../design/appearance.md#layered-clothing).

| Member | Status | Note |
|---|---|---|
| `BaseWrap`: `CageMeshContent`, `CageMeshId`, `CageOrigin`, `ImportOrigin`, `CageOriginWorld`, `ImportOriginWorld` | Built | A script may give a cage an `EditableMesh` by `Content.fromObject`. `ImportOrigin` is kept and changes nothing |
| `WrapLayer`: `ReferenceMeshContent`, `ReferenceMeshId`, `ReferenceOrigin`, `ReferenceOriginWorld`, `BindOffset`, `Enabled`, `Order`, `Puffiness`, `ShrinkFactor` | Built | |
| `WrapLayer.AutoSkin`, `StarterPlayer.LoadCharacterLayeredClothing` | Built | A garment with no bones, and with `AutoSkin` off, is fitted and then stays rigid |
| `WrapLayer`: `RotateUniformScaleContent`, `UniformScaleContent`, `NonUniformScaleContent` | Built | By the red of the image, as documented |
| `WrapLayer.TargetShaping`, `WrapTarget.Stiffness` | Not built | Kept, and change nothing. `Stiffness` is deprecated |
| `WrapTarget` as the surface clothes lie on | Built | The default character has none, so on it a garment keeps its own shape and only moves with the limbs |
| `WrapDeformer`: what it draws, `SetCageMeshContent`, `CreateEditableMeshAsync`, `GetDeformedCFrameAsync` | Built | |
| `WrapTextureTransfer`, `CreateTextureInCageSpaceAsync`, `CreateTextureInTargetSpaceAsync` | Not built | They draw on an `EditableImage` through a cage, which nothing here does |
| `Color`, `DebugMode` | Not built | Studio's aids. Scripts may not use them |

## HumanoidDescription

| Member | Status | Note |
|---|---|---|
| Scales and limb colours | Built | A colour that was never set leaves the limb as it is. `BodyTypeScale` and `ProportionScale` only stretch and narrow |
| `Shirt`, `Pants`, `GraphicTShirt`, `Face` | Built | By an image of the game's with that id, or a model |
| The accessory lists, `AccessoryDescription`, `GetAccessories`, `SetAccessories` | Partial | One given as an `Instance` always works. One given by id needs the game's model of that id, and [the packager bakes no models](../design/known-gaps.md) |
| `AccessoryDescription`: `IsLayered`, `Order`, `Puffiness` | Built | Set on the garment's `WrapLayer`. `Position`, `Rotation` and `Scale` move a rigid one only |
| `Head`, `Torso`, the arms and legs, `BodyPartDescription` | Partial | The same |
| The animations | Built | The default animation script plays them, and a game's own `Animate` script is given them |
| `MoodAnimation`, `StaticFacialAnimation` | Built | [Played by the default animation script](../design/client-scripts.md#the-animation-script), if the game holds the animation; a game's own `Animate` script gets it in its `mood` value |
| `UseAvatarSettings` | Not built | Held |
| Emotes, equipped emotes and their events | Built | |

## Controllers

How they work is in [controllers and sensors](../design/controllers.md).

| Member | Status | Note |
|---|---|---|
| `ControllerManager`: `ActiveController`, `BaseMoveSpeed`, `BaseTurnSpeed`, `FacingDirection`, `MovingDirection`, `UpDirection`, `RootPart`, `GroundSensor`, `ClimbSensor` | Built | On the side that simulates the part. Its page has no methods, so there is no `GetControllers` |
| `ControllerBase`: `Active`, `MoveSpeedFactor`, `BalanceRigidityEnabled` | Built | |
| `GroundController`, `AirController`, `ClimbController`, `SwimController` | Built | Every member their pages describe. `StandForce`, `StandSpeed` and `AccelerationLean` are on no page and are held |
| `SensorBase`: `UpdateType`, `Sense`, `OnSensorOutputChanged` | Built | |
| `ControllerPartSensor`: `SensedPart`, `SensedMaterial`, `HitFrame`, `HitNormal`, `SearchDistance`, `SensorMode`, `LadderSearchHeight`, `LadderSearchOffset` | Built | The classic modes look as the others do |
| `BuoyancySensor`: `FullySubmerged`, `TouchingSurface` | Built | |
| `AtmosphereSensor`: `AirDensity`, `RelativeWindVelocity` | Built | |
| `FluidForceSensor`: `Force`, `Torque`, `CenterOfPressure`, `EvaluateAsync` | Built | By our own law of the air. Zero for a living character, which feels none |

## Seats

| Member | Status | Note |
|---|---|---|
| `Seat`: `Sit`, `Occupant`, `Disabled`, the seat weld, sitting by touch, jumping out | Built | |
| `VehicleSeat`: the same, and `Throttle`, `Steer`, `ThrottleFloat`, `SteerFloat` | Built | From the driver's controls, on the server too |
| `VehicleSeat`: `MaxSpeed`, `Torque`, `TurnSpeed`, `AreHingesDetected` | Built | It turns the [hinges it finds](../design/controllers.md#vehicles). A `HingeConstraint` is for a script to drive |
| `HeadsUpDisplay` | Built | By [a default script](../design/client-scripts.md#the-speed-display) |
| A rider's weight and body | Built | A seat feels both: what the rider's head, trunk or held tool meets stops the vehicle, and what hits them moves it. Its limbs collide only where a script has them |

## The player's own avatar

Not built. PlaceWright is to have its own choice of appearance when a player first plays; what is there for it is in [appearance](../design/appearance.md#a-players-own-look).
