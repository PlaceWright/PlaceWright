# Players

The detail of the Players, Tools, and Teams and leaderboards rows of the [feature list](index.md). How they are built is in [players](../design/players.md) and [seats, tools and teams](../design/seats-tools-teams.md).

Each line is Built, Partial or Not built, as in the feature list. A game of its own has no platform behind it: no accounts, friends or groups. What a script asks of one gets the answer in the note, so that a game written for Roblox goes on; such a line is marked Platform.

**Proposed:** the answer is what Roblox gives for a player who has no friends, no groups and nothing chosen: an empty page, an empty list, false or 0, in the documented shape. A call fails only where Roblox raises an error too, or where a script would count on something that did not happen. Those that fail are:

- `GetNameFromUserIdAsync` and `GetUserIdFromNameAsync` for someone who is not here, and `GroupService:GetGroupInfoAsync`: Roblox raises an error for a user or a group that does not exist, and a made-up name would be shown as true.
- `BanAsync`: a game told that it worked would leave the banned player free to come back.
- [`AssetService:CreatePlaceAsync`, `SavePlaceAsync` and their kin](assets.md): what was to be kept would be lost. `TeleportService:PromptExperienceDetailsAsync`: there is no page to show.

## Players

| Member | Status | Note |
|---|---|---|
| `LocalPlayer`, `NumPlayers`, `GetPlayers`, `GetPlayerFromCharacter`, `GetPlayerByUserId` | Built | |
| `PlayerAdded`, `PlayerRemoving` | Built | |
| `CharacterAutoLoads`, `RespawnTime` | Built | |
| `GetNameFromUserIdAsync`, `GetUserIdFromNameAsync` | Platform | Know the players who are here; for anyone else they fail |
| `GetHumanoidDescriptionFromUserId`, `CreateHumanoidModelFromUserId` and their `Async` forms | Built | What the user [chose](../design/appearance.md#a-players-own-look) if they are here, or what the game's `users` folder says of them, or the look everyone has, or our default one |
| `GetHumanoidDescriptionFromOutfitId` and its `Async` form | Built | An outfit of the game's own, from its `outfits` folder |
| `GetCharacterAppearanceAsync`, `GetCharacterAppearanceInfoAsync` | Built | Of the same look: a model of what is worn, and a list of it |
| `CreateHumanoidModelFromDescription` and its `Async` form | Built | R15, or an R6 body of our own |
| `GetUserThumbnailAsync` | Platform | No picture, and not ready |
| `MaxPlayers` | Built | What the server was started with (`--max-players`); one more is refused |
| `PreferredPlayers` | Partial | Held; the coordinator fills a server up to `MaxPlayers` |
| `GetFriendsAsync` | Platform | `FriendPages` with nobody in them, for any user |
| `GetProfileConfigurationFromUserIdAsync` | Platform | On the server: an empty dictionary, a player who chose no background and no frame |
| `BanAsync` | Platform | Fails: a script's ban is not written to the [host's bans](../design/admin-panel.md#bans), so nothing would keep the player out. A game can keep its own list in a data store and `Kick` |
| `UnbanAsync`, `GetBanHistoryAsync` | Platform | On the server: does nothing, and `BanHistoryPages` with nothing in them, since no script bans anyone |
| `BubbleChat`, `ClassicChat` | Not built | Of the legacy [chat](chat.md) |

## Player

| Member | Status | Note |
|---|---|---|
| `Name`, `DisplayName`, `UserId`, `Character` | Built | |
| `CharacterAdded`, `CharacterRemoving`, `CharacterAppearanceLoaded`, `HasAppearanceLoaded` | Built | |
| `LoadCharacter`, `LoadCharacterAsync`, `LoadCharacterWithHumanoidDescription` and its `Async` form | Built | On the server. They [yield](../design/players.md#loading-a-character) |
| `CharacterAppearanceId`, `CanLoadCharacterAppearance` | Built | Whose chosen look is worn, and whether one is |
| `ClearCharacterAppearance`, `LoadCharacterAppearance` | Built | |
| `Team`, `TeamColor`, `Neutral`, `RespawnLocation` | Built | |
| `Move`, `DistanceFromCharacter` | Built | |
| The camera, control and display settings taken from `StarterPlayer` | Built | [Which](../design/client-scripts.md#the-starter-containers) |
| `leaderstats` | Built | Kept and told to every client like any child, and [shown](#teams) |
| `GetJoinData` | Built | Where a [teleport](../design/teleports.md#data) came from and its data. `LaunchData` is empty: nobody joins by a link |
| `PartyId` | Built | Empty: parties are the platform's |
| `Presence` | Partial | `Connected` from the start: a player is made once its client has come |
| `GetNetworkPing` | Built | The round trip, measured once a second; 0 in single player |
| `IsFriendsWith`, `IsInGroup`, `GetRankInGroup`, `GetRoleInGroup`, `GetFriendsOnline`, `IsVerified` and their kin | Platform | No friends, no groups |
| `MembershipType`, `HasRobloxSubscription` | Built | Premium for who has [the subscription the developer named](../design/subscriptions.md#roblox-premium), from just after they join; `None` otherwise |
| `AddReplicationFocus`, `RemoveReplicationFocus`, `ReplicationFocus`, `RequestStreamAroundAsync`, `GameplayPaused` | Built | [Streaming](../design/streaming.md) |
| `Kick` | Built | The player's client is told why |
| `GetMouse` | Built | [The mouse](input.md#mouse) |
| `Idled` | Built | [With input](input.md#the-rest) |
| `OnTeleport` | Built | [On both sides](../design/teleports.md#what-scripts-see) |
| `Chatted` | Built | For what a player says in the [chat](chat.md), on the server and on that player's own client |
| `GetCameraState`, `LoadCharacterWithAvatarRulesAsync` | Platform | They need Server Authority and avatar settings |
| `SaveNumber`, `LoadNumber` and the rest of the older data saving | Platform | Roblox no longer keeps what they save |

## StarterPlayer

| Member | Status | Note |
|---|---|---|
| The `Character` settings, `AutoJumpEnabled`, `NameDisplayDistance`, `HealthDisplayDistance`, `LoadCharacterAppearance` | Built | |
| The camera and mouse lock settings | Built | |
| `DevComputerMovementMode`, `DevComputerCameraMovementMode`, `DevTouchMovementMode`, `DevTouchCameraMovementMode` | Built | |
| `StarterCharacter`, `StarterHumanoid`, `StarterHumanoidDescription` | Built | |
| `StarterCharacterScripts`, `StarterPlayerScripts`, `CreateDefaultPlayerModule` | Built | |
| `ClassicDeath` | Built | Off, `BreakJointsOnDeath` is off for each character, which goes [limp](../design/players.md#health-and-death) |
| `UserEmotesEnabled` | Platform | Emotes a user owns. A game's own play whatever it says |
| `LuaCharacterController` | Not built | Held |
| `LoadCharacterLayeredClothing` | Built | See [layered clothing](characters.md#layered-clothing) |

## Tools

| Member | Status | Note |
|---|---|---|
| `StarterPack`, `StarterGear`, `Backpack` | Built | Filled at each spawn |
| `Equipped`, `Unequipped`, `Activated`, `Deactivated`, `Activate`, `Deactivate`, `Enabled` | Built | On the client and the server. The player's own client gets the `Mouse` with `Equipped` |
| `Grip` and its four parts, `RequiresHandle`, `CanBeDropped`, `ManualActivationOnly` | Built | |
| Dropping and picking up | Built | |
| The bar of tools on the screen, its keys, `TextureId` | Built | [A default script](../design/client-scripts.md#the-tool-bar) of our own: ten places, and a panel for the rest that tools are dragged to and from, by mouse or finger |
| `ToolTip` | Built | Over the tool in the bar while the mouse is on it |
| The arm that holds a tool, and `toolanim` | Built | Slash and lunge. A game finds the pose in [`Animate.toolnone`](../design/client-scripts.md#what-a-game-finds-in-it), to stop it or put another |
| Scripts in a tool | Built | A `LocalScript` and a server `Script` run in the backpack and in the hand |

## Teams

| Member | Status | Note |
|---|---|---|
| `Teams:GetTeams`, `RebalanceTeams` | Built | |
| `Team`: `AutoAssignable`, `TeamColor`, `GetPlayers`, `PlayerAdded`, `PlayerRemoved` | Built | |
| Team spawns, `AllowTeamChangeOnTouch` | Built | |
| `AutoColorCharacters`, `Score` | Not built | Held; Roblox no longer uses them |
| The list of players on the screen | Built | [A default script](../design/client-scripts.md#the-list-of-players) of our own: names, `leaderstats` in columns, `IsPrimary` and `Priority`, teams, Tab. The Friends and Global views need the platform |

## Teleports

How they work is in [teleports](../design/teleports.md).

| Member | State | Notes |
|---|---|---|
| `TeleportService`: every method and event | Built | What needs the platform answers as a game without one |
| `TeleportOptions` | Built | `ShouldReserveServer`, `ServerInstanceId`, `ReservedServerAccessCode`, `SetTeleportData`, `GetTeleportData` |
| `TeleportAsyncResult` | Built | `PrivateServerId`, `ReservedServerAccessCode` |

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `BackpackItem` | Built | What a `Tool` is, for `IsA` |
| `HopperBin`, `Flag` | Not built | The tools and flags from before `Tool`. A `HopperBin` cannot be taken in hand; a `Flag` is a `Tool`, and a `FlagStand` never fires `FlagCaptured` |
