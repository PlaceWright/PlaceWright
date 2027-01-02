# Platform services, Studio's classes and the engine's own

The detail of the Platform services row of the [feature list](index.md), and every class a script can come by that a running game has no use for. A service named here can be got with `GetService`, an instance of a class loads from a place file and replicates, and their properties read and write; a method marked Not built is not a member, so a call to it is an error a script can catch with `pcall`.

## What Roblox's own platform answers

A game of its own has no platform behind it. **Proposed:** the ones a game leans on answer [as for a player who has nothing there](players.md), marked Platform; those marked Not built are still to be given such answers. What Roblox lets only a server call, or a client only for its own player, fails here too.

| Class | State | Notes |
|---|---|---|
| `BadgeService` | Platform | The game has no badges. `UserHasBadgeAsync` and `AwardBadgeAsync`, and both without `Async`, give false; `GetUserBadgesAsync` and `CheckUserBadgesAsync` an empty list; `IsDisabled` true, since none can be awarded; `IsLegal` true, as documented. `GetBadgeInfoAsync` fails: there is no such badge |
| `GroupService` | Platform | Nobody is in a group, as a [`Player`](players.md#player) answers too. `GetGroupsAsync` gives an empty list, `GetRolesInGroupAsync` `IsMember` false and no `Roles`, `GetAlliesAsync` and `GetEnemiesAsync` empty `StandardPages`, and `PromptJoinAsync` shows nothing and gives `None`. `GetGroupInfoAsync` fails: there is no such group |
| `UserService` | Platform | `GetUserInfosByUserIdsAsync` gives `Id`, `Username`, `DisplayName` and `HasVerifiedBadge` of those asked for who are in the server, and leaves out the rest, as Roblox does an id of nobody. `GetUserFromGlobalUserIdAsync` is not built |
| `PolicyService` | Platform | `GetPolicyInfoForPlayerAsync` gives every documented field, the same for each player. True: `IsContentSharingAllowed`, `IsPaidItemTradingAllowed`, `IsEndlessContentLoadAllowed`, `IsEndlessContentAutoplayAllowed`. False: `ArePaidRandomItemsRestricted` and `IsSubjectToChinaPolicies`, which would hold a player back, and `AreAdsAllowed`, `IsEligibleToPurchaseCommerceProduct` and `IsPhotoToAvatarAllowed`, which need the platform. `IsEligibleToPurchaseSubscription` is true in a game that has one for sale. `AllowedExternalLinkReferences` is empty. Nothing is known of a player's age or country, so a game that must keep to a law asks for them itself. `CanViewBrandProjectAsync` gives false |
| `SocialService` | Partial | `GetPlayersByPartyId` and `GetPartyAsync` answer that there are [no parties](../design/teleports.md). Invitations, calls, events and the self view are not built |
| `ExperienceInviteOptions` | Not built | Keeps its properties |
| `AnalyticsService` | Platform | Every `Log` method and the older `Fire` ones are taken and do nothing: nobody gathers the events. A `Log` method fails without a player or its second argument. `GetPlayerSegmentsAsync` and `GetDurationLoggerTimestamp` are not built |
| `ConfigService`, `ConfigSnapshot` | Not built | Settings changed from the site while a game runs, and `SetTestingValue` |
| `MatchmakingService` | Not built | A server's attributes for the platform's matchmaking |
| `CaptureService`, `Capture`, `ScreenshotCapture`, `CapturesPages`, `ScreenshotHud` | Not built | Screenshots and videos in the player's gallery |
| `ExperienceNotificationService`, `NotificationService` | Not built | Notifications outside the game |
| `RecommendationService`, `RecommendationPages` | Not built | |
| `ModerationService` | Not built | |
| `GenerationService`, `TextGenerator` | Not built | Models and text made by Roblox's own machines |
| `MLService`, `MLSession` | Not built | |
| `AuthService`, `IntegrityService` | Not built | |
| `OpenCloudService`, `OpenCloudApiV1`, `HttpRbxApiService` | Not built | Deprecated, or for Roblox alone. A server asks the Open Cloud with [`HttpService`](services.md#httpservice) |
| `PointsService`, `GamePassService` | Not built | Deprecated. Roblox gives no points any more, and passes are `MarketplaceService`'s |
| `VoiceChatService` | Not built | There is no voice chat: its properties are read, and `IsVoiceEnabledForUserIdAsync` and `GetChatGroupsAsync` are not there |
| `PlayerRole` | Not built | On no public page |
| `FriendPages`, `BanHistoryPages`, `InventoryPages`, `CatalogPages`, `OutfitPages` | Platform | What calls to the platform give. The first two are given [with nothing in them](players.md#players); the calls that give the others fail |

## Buying

With the [Purchases row](index.md#less-common). [Purchases](../design/purchases.md) says how they work.

| Class | State | Notes |
|---|---|---|
| `MarketplaceService` | Partial | Developer products, game passes and [subscriptions](../design/subscriptions.md), for real money: `PromptProductPurchase`, `PromptGamePassPurchase` and their finished events, `ProcessReceipt`, `UserOwnsGamePassAsync`, `GetProductInfo` and its `Async` form, and all the members for subscriptions and Roblox Premium. Subscriptions are sold through PayPal, and in hosted games also through Google Play, and a player finds theirs in [the game's menu](../design/subscriptions.md#in-the-games-menu). `PromptPurchase`, `PromptBundlePurchase` and `PromptBulkPurchase` say the item is not for sale, and `PlayerOwnsAsset`, `PlayerOwnsBundle` and their `Async` forms give false. Not there: `BindReceiptHandler`, `GetDeveloperProductsAsync`. [What is known of an asset](assets.md#by-id-in-a-running-game) comes from it too |
| `CommerceService` | Not built | Goods of the real world |
| `CreatorStoreService` | Not built | A script may use nothing of it |
| `AdService`, `AdPortal`, `AdPlacement` | Not built | There are no ads. [`AdGui`](gui.md#classes) shows its fallback |

## Avatars

With the [Avatars row](index.md#less-common).

| Class | State | Notes |
|---|---|---|
| `AvatarEditorService` | Not built | The player's own avatar, inventory and the catalogue |
| `AvatarCreationService` | Not built | Avatars made in a game and sold on the platform |
| `AvatarRules`, `AvatarBodyRules`, `AvatarClothingRules`, `AvatarAccessoryRules`, `AvatarAnimationRules`, `AvatarCollisionRules` | Not built | Kept, and hold no character to anything. `Humanoid:ApplyAvatarRulesAsync` is not there |
| `AvatarEffectDescription` | Not built | On no public page |

## Virtual reality and voice

| Class | State | Notes |
|---|---|---|
| `VRService` | Not built | `VREnabled` is false, so a script that asks first goes on. `GetUserCFrame` and the rest of its methods are not there |

## For Studio, plugins and tests

They do nothing in a running game on Roblox either, or are refused to its scripts.

| Class | Notes |
|---|---|
| `ChangeHistoryService`, `Selection`, `StudioTestService`, `StudioTheme`, `PluginManagementService`, `PackageService`, `Packages`, `PublishService`, `PlacesService`, `HeightmapImporterService`, `StylingService` | |
| `PackageLink`, `ReflectionMetadata`, `ReflectionMetadataCallbacks`, `ReflectionMetadataClass`, `ReflectionMetadataClasses`, `ReflectionMetadataEnum`, `ReflectionMetadataEnumItem`, `ReflectionMetadataEnums`, `ReflectionMetadataEvents`, `ReflectionMetadataFunctions`, `ReflectionMetadataItem`, `ReflectionMetadataMember`, `ReflectionMetadataProperties`, `ReflectionMetadataYieldFunctions` | Data that loads with a place |
| `Annotation`, `WorkspaceAnnotation`, `SelectionHighlightManager`, `VisualizationMode`, `VisualizationModeCategory`, `VisualizationModeService` | What Studio draws over a place |
| `AssetDeliveryProxy`, `AssetPatchSettings`, `IncrementalPatchBuilder`, `PatchBundlerFileWatch`, `PatchMapping`, `ScriptBuilder`, `SyncScriptBuilder`, `TextDocument`, `File` | |
| `RemoteCommandService`, `RemoteDebuggerServer`, `UniqueIdLookupService`, `LinkedInstanceService`, `DataModelSession`, `ILegacyStudioBridge` | |
| `TestSuite`, `TestCase`, `TestExecutionContext`, `TestFailure`, `TestResult`, `TestRunResult`, `FunctionalTest`, `RenderingTest` | With [`TestService`](services.md#guiservice-stats-and-settings) |
| `VirtualInput`, `VirtualInputManager`, `VirtualUser` | Input made by a script. `UserInputService:CreateVirtualInput` is not there |
| `MicroProfilerService`, `ScriptProfilerService`, `HeapProfilerService`, `SceneAnalysisService`, `StopWatchReporter` | Measuring. None is built |

## The engine's own

Services of Roblox's engine that give a script nothing to use, and classes on no public page. None is built, and a game that names one misses nothing but the last row.

| Class | Notes |
|---|---|
| `BrowserService`, `CookiesService`, `LoginService`, `FriendService`, `LuaWebService`, `SessionCheckService`, `GenericChallengeService`, `PermissionsService`, `PlayerDataService`, `PlayerData`, `MomentsService`, `UGCValidationService`, `VoiceChatInternal`, `AnimationFromVideoCreatorService`, `VideoCaptureService`, `VideoScreenCaptureService` | |
| `CacheableContentProvider`, `MeshContentProvider`, `SolidModelContentProvider`, `SlimContentProvider`, `HSRDataContentProvider`, `HiddenSurfaceRemovalAsset`, `PartOperationAsset`, `ClusterPacketCache`, `Preloaded` | |
| `Geometry`, `Hopper`, `Visit`, `FlagStandService`, `SpawnerService`, `TimerService`, `GuidRegistryService`, `ScriptService`, `StartupMessageService`, `ConfigureServerService`, `FeatureRestrictionManager`, `ServiceVisibilityService`, `PopLatencyService`, `TraceRouteService`, `VisibilityCheckDispatcher`, `ProcessInstancePhysicsService`, `UIDragDetectorService`, `VRStatusService` | `Hopper` is the older name of `StarterPack` |
| `KeyboardService`, `MouseService`, `TouchInputService`, `TextBoxService` | Scripts read input by [`UserInputService`](input.md#userinputservice) |
| `MemStorageService`, `MemStorageConnection`, `InstanceExtensionsService`, `InstanceRegistryService` | |
| `AuroraScriptService`, `ControlState`, `CustomEvent`, `CustomEventReceiver`, `FeatureMatchingService`, `FeatureMatchingTable`, `OperationGraph`, `Path3D` | On no public page, or without a word of what they do, though a script may call some of them |
