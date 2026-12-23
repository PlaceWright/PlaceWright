# Characters

The detail of the Characters, Seats and vehicles, and Avatars rows of the [feature list](index.md). How they are built is in [the character](../design/character.md), [seats, tools and teams](../design/seats-tools-teams.md) and [appearance](../design/appearance.md).

Each line is Built, Partial or Not built, as in the feature list.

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
| `TargetPoint` | Partial | Held; the `Mouse` that sets it is not built |
| `EvaluateStateMachine` | Built | Off, the character is left to physics and the script |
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
| `BreakJointsOnDeath` | Partial | Off, the body stays standing where it died instead of falling over |
| `GetCanCollideOnDeath` | Partial | Gives the fallback it was asked with: there are no avatar rules |

## Humanoid: name and health on the screen

| Member | Status | Note |
|---|---|---|
| `DisplayName`, `DisplayDistanceType`, `NameDisplayDistance`, `HealthDisplayDistance`, `HealthDisplayType` | Built | By [a default script](../design/client-scripts.md#names-and-health) |
| `NameOcclusion` | Built | By what is before the head |

## Humanoid: animation

| Member | Status | Note |
|---|---|---|
| `LoadAnimation`, `GetPlayingAnimationTracks` | Built | As the `Animator`'s, which is made if it is missing |
| `AnimationPlayed` | Not built | Can be connected; the `Animator` does not tell yet |
| `PlayEmote`, `PlayEmoteAsync` | Built | An emote whose animation the game holds; another plays an empty track |

## Humanoid: tools and touch

| Member | Status | Note |
|---|---|---|
| `EquipTool`, `UnequipTools` | Built | [Tools](players.md#tools) |
| `Touched` | Not built | Can be connected. `placewright_players::limb_touched` fires it, for the touch events to call |

## Humanoid: looks

| Member | Status | Note |
|---|---|---|
| `AddAccessory`, `GetAccessories`, `RemoveAccessories` | Built | An accessory that is only parented to a character hangs too |
| `ApplyDescription`, `ApplyDescriptionReset` and their `Async` forms, `ApplyDescriptionFinished`, `GetAppliedDescription` | Built | See [descriptions](#humanoiddescription) |
| `AutomaticScalingEnabled` and the six scale values | Built | R15 only, as documented |
| `BuildRigFromAttachments`, `ReplaceBodyPartR15`, `GetBodyPartR15`, `GetLimb` | Built | |
| `RigType` | Built | R6 and R15, from a `StarterCharacter` or a made model |
| `CollisionType`, `UsesAvatarCollider` | Not built | Held. Every character is one capsule |
| `ApplyAvatarRulesAsync` | Not built | There are no avatar settings |
| `AddStatus`, `AddCustomStatus` and the rest of the statuses | Not built | Roblox calls them unfinished and says not to use them |

## What is worn

| Instance | Status | Note |
|---|---|---|
| `Accessory`, `Hat`, `AttachmentPoint` | Built | Held by a weld on the attachment of the same name |
| Layered clothing | Partial | Hung as a rigid accessory. It is not fitted to the body |
| `BodyColors` | Built | |
| `Shirt`, `Pants`, `ShirtGraphic` | Built | Drawn from the classic template on blocky limbs. A limb that is a custom mesh shows none |
| `CharacterMesh` | Built | On an R6 body: its mesh with the overlay image, or else the base one |
| Faces | Built | A `Decal` on the head |
| Dynamic heads, mood animations, makeup | Not built | |

## HumanoidDescription

| Member | Status | Note |
|---|---|---|
| Scales and limb colours | Built | A colour that was never set leaves the limb as it is. `BodyTypeScale` and `ProportionScale` only stretch and narrow |
| `Shirt`, `Pants`, `GraphicTShirt`, `Face` | Built | By an image of the game's with that id, or a model |
| The accessory lists, `AccessoryDescription`, `GetAccessories`, `SetAccessories` | Partial | One given as an `Instance` always works. One given by id needs the game's model of that id, and [the packager bakes no models](../design/known-gaps.md) |
| `Head`, `Torso`, the arms and legs, `BodyPartDescription` | Partial | The same |
| The animations | Built | The default animation script plays them, and a game's own `Animate` script is given them |
| `MoodAnimation`, `StaticFacialAnimation`, `UseAvatarSettings` | Not built | Held |
| Emotes, equipped emotes and their events | Built | |

## Seats

| Member | Status | Note |
|---|---|---|
| `Seat`: `Sit`, `Occupant`, `Disabled`, the seat weld, sitting by touch, jumping out | Built | |
| `VehicleSeat`: the same, and `Throttle`, `Steer`, `ThrottleFloat`, `SteerFloat` | Built | From the driver's controls, on the server too |
| `VehicleSeat`: `MaxSpeed`, `Torque`, `TurnSpeed`, `AreHingesDetected` | Not built | Held. The seat turns no motors by itself; a script drives constraints from the pedals |
| `HeadsUpDisplay` | Not built | No speed is shown |
| The weight of a rider | Not built | A vehicle feels no rider, and a rider's body hits nothing |

## The player's own avatar

Not built. PlaceWright is to have its own choice of appearance when a player first plays; what is there for it is in [appearance](../design/appearance.md#a-players-own-look).
