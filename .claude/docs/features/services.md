# Utility services, text filtering and localisation

Every member a game's script can use of the smaller services. How they work is in [web services](../design/web-services.md), [localisation](../design/localization.md) and [the scheduler and the Luau binding](../design/scheduler-and-luau.md). All of it works in single player, on a server and in a browser, where its note does not say otherwise.

## HttpService

| Member | State | Notes |
|---|---|---|
| `GetAsync`, `PostAsync`, `RequestAsync` | Built | On a server, where the place has `HttpEnabled`. 500 a minute |
| `GetSecret`, and the `Secret` type with `AddPrefix` and `AddSuffix` | Built | From the server's `--secrets` file |
| `JSONEncode`, `JSONDecode`, `UrlEncode`, `GenerateGUID` | Built | On both sides |
| `HttpEnabled` | Built | As the place has it; no script sets it |
| `CreateWebStreamClient`, `WebStreamClient` | Refused | For Studio alone on Roblox |

## ContentProvider

| Member | State | Notes |
|---|---|---|
| `PreloadAsync`, with its callback, and `Preload` | Built | Instances, with all that is in them, and ids |
| `GetAssetFetchStatus`, `GetAssetFetchStatusChangedSignal`, `AssetFetchFailed` | Built | From the client's own loaders |
| `RequestQueueSize` | Built | |
| `BaseUrl` | Built | Empty: nothing is fetched from a site |
| `RegisterEncryptedAsset`, `RegisterDefaultEncryptionKey`, `RegisterSessionEncryptedAsset`, their opposites and `ListEncryptedAssets` | Built | Kept. No file of a pack is encrypted |

## Debris

| Member | State | Notes |
|---|---|---|
| `AddItem`, `MaxItems` | Built | |
| `SetLegacyMaxItems` | Built | Taken, and changes nothing |

## ReflectionService

Every member. What it knows is [the table of the script API](../design/values-and-class-data.md#the-table-of-the-script-api).

| Member | State | Notes |
|---|---|---|
| `GetClasses`, `GetClass` | Built | `Name`, `Superclass`, `Subclasses`, `Serialized`, `Permits` and `Display`. A class nobody has heard of is nil |
| `GetPropertiesOfClass`, `GetMethodsOfClass`, `GetEventsOfClass` | Built | Each member with its `Owner`, types, parameters, `Permits` and `Display`, in Studio's order. What is told of an unusual member by Roblox's own words alone, the `Context` of some methods, is left out |
| A filter: `Security` and `ExcludeDisplay`, `IsA` for classes, `ExcludeInherited` and `ExcludeEphemeral` for members | Built | Without `Security`, what a game's script may use |

## EncodingService

| Member | State | Notes |
|---|---|---|
| `Base64Encode`, `Base64Decode` | Built | |
| `ComputeBufferHash`, `ComputeStringHash` | Built | Every `HashAlgorithm`: BLAKE2b, BLAKE3, MD5, SHA-1 and SHA-256 |
| `CompressBuffer`, `DecompressBuffer`, `GetDecompressedBufferSize` | Built | Zstandard, at every level from -7 to 22 |

## SerializationService

| Member | State | Notes |
|---|---|---|
| `SerializeValue`, `DeserializeValue` | Built | Every type Roblox takes, in the bytes Studio makes, with its limits |
| `SerializeInstancesAsync`, `DeserializeInstancesAsync` | Refused | For plugins and Open Cloud alone on Roblox |

## RunService, beyond its signals

| Member | State | Notes |
|---|---|---|
| `BindToRenderStep`, `UnbindFromRenderStep` | Built | |
| `BindToAnimation`, `BindToSimulation`, by rate and priority | Built | |
| `BindToAnimationParallel`, `BindToSimulationParallel` | Built | For a script under an `Actor`. They run after the others, one at a time: there is no parallel Luau |
| `GetPredictionStatus`, `SetPredictionMode`, `Misprediction`, `Rollback` | Built | As in a game without server authority: nothing is predicted |
| `FrameNumber` | Built | |

## StarterGui and PlayerGui

| Member | State | Notes |
|---|---|---|
| `SetCoreGuiEnabled`, `GetCoreGuiEnabled` | Built | For the list of players, the tool bar, the health bar and the [chat](chat.md). The list and the chat stay off in a game whose [project](../packager.md#the-project-file) leaves them out |
| `SetCore("SendNotification")` | Built | Up to three cards at the bottom right, with a title, a text, an icon, buttons and a callback, drawn by the default script `DefaultNotifications` |
| `SetCore("TopbarEnabled")` | Built | Takes away the core menu's button, the list of players, the tool bar and the health bar. Escape still opens the menu |
| `SetCore("ResetButtonCallback")` | Built | The core menu's **Reset**: false takes it away, and a `BindableEvent` is fired in its place |
| `CoreGuiConfiguration.PlayerListConfiguration`: `Enabled`, `Open` | Built | `Enabled` is of `BaseCoreGuiConfiguration`. Takes the list of players away, and opens and closes it. `Open` follows Tab, the button and the cross |
| `CoreGuiConfiguration`: `CapturesViewConfiguration`, `SelfViewConfiguration` | Built | Kept. What they would show is not here |
| `ChatActive`, `ChatMakeSystemMessage` | Built | Open and close the [chat](chat.md), and write a line in it |
| `ChatWindowSize`, `ChatWindowPosition`, `PointsNotificationsActive`, `BadgesNotificationsActive`, `AvatarContextMenuEnabled`, `DevConsoleVisible` | Built | Kept and given back. What they would show is not here |
| `GetBlockedUserIds`, `PlayerBlockedEvent` and its kin | Built | Nobody is blocked, muted or a friend |
| `PromptSendFriendRequest`, `PromptBlockPlayer` and their kin | Taken | Do nothing: they are the platform's |
| `PlayerGui:SetTopbarTransparency`, `GetTopbarTransparency`, `TopbarTransparencyChangedSignal` | Built | Kept. Deprecated on Roblox, where they change nothing either |

## GuiService, Stats and settings

| Member | State | Notes |
|---|---|---|
| `GuiService`: selection, insets, the menu, what is paused | Built | In [the GUI list](gui.md) |
| `GuiService:SendNotification`, `DismissNotification` | Refused | Not yet turned on for any game on Roblox; the errors are Studio's |
| `Stats`, with its `StatsItem`s | Built | `InstanceCount` counts; every other number is 0, as nothing measures it. `RunningAverageItemInt`, `RunningAverageItemDouble`, `RunningAverageTimeIntervalItem` and `TotalCountTimeIntervalItem` are kinds of item |
| `UserGameSettings` | Built | What a script may set is kept for the run |
| `TestService` | Not here | For tests in Studio |

## TextService

| Member | State | Notes |
|---|---|---|
| `FilterStringAsync` | Built | On a server, by the developer's [filter](../design/web-services.md#filtering). Without one a text is shown as it is |
| `TextFilterResult`: `GetNonChatStringForBroadcastAsync`, `GetNonChatStringForUserAsync`, `GetChatForUserAsync` | Built | |
| `FilterAndTranslateStringAsync`, `TextFilterTranslatedResult` | Refused | Roblox no longer supports it |
| `GetTextSize`, `GetTextBoundsAsync` with `GetTextBoundsParams` | Built | |
| `GetTextSizeOffsetAsync` | Built | 0: there is no setting for larger text |
| `GetFamilyInfoAsync` | Built | The faces the engine has of a family; a game's own family goes by its id's number |

## Localisation

| Member | State | Notes |
|---|---|---|
| `LocalizationService.RobloxLocaleId`, `SystemLocaleId`, `Player.LocaleId` | Built | |
| `GetTranslatorForPlayerAsync`, `GetTranslatorForPlayer`, `GetTranslatorForLocaleAsync` | Built | |
| `GetCountryRegionForPlayerAsync` | Built | By the machine's own setting |
| `GetTableEntries` | Built | |
| `GetCorescriptLocalizations` | Built | Empty: the engine's own words are English |
| `LocalizationTable`: every method, `SourceLocaleId`, and tables in tables | Built | The hidden, deprecated `DevelopmentLanguage` and `Root` do nothing |
| `Translator`: `FormatByKey`, `Translate`, `LocaleId` | Built | Every way of writing a parameter |
| `GuiBase2d.AutoLocalize`, `RootLocalizationTable`; `LocalizedText` | Built | |
| The game's translations from the site | Built | As a CSV file in [the project](../design/localization.md#a-games-translations) |
| Automatic translation, and text captured from the interface | The platform's | |
