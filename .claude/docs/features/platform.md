# Platform services, Studio's classes and the engine's own

The detail of the Platform services row of the [feature list](index.md), and every class a script can come by that a running game has no use for. A service named here can be got with `GetService`, an instance of a class loads from a place file and replicates, and their properties read and write; a method marked Not built is not a member, so a call to it is an error a script can catch with `pcall`.

## What Roblox's own platform answers

A game of its own has no platform behind it. How the ones a game leans on should answer is not decided.

| Class | State | Notes |
|---|---|---|
| `BadgeService` | Not built | `AwardBadgeAsync`, `UserHasBadgeAsync`, `CheckUserBadgesAsync`, `GetBadgeInfoAsync`, `GetUserBadgesAsync` and the older names |
| `GroupService` | Not built | `GetGroupsAsync`, `GetGroupInfoAsync`, `GetRolesInGroupAsync`, `GetAlliesAsync`, `GetEnemiesAsync`, `PromptJoinAsync`. A [`Player`](players.md#player) answers that it is in no group |
| `UserService` | Not built | `GetUserInfosByUserIdsAsync`, `GetUserFromGlobalUserIdAsync` |
| `PolicyService` | Not built | `GetPolicyInfoForPlayerAsync`, `CanViewBrandProjectAsync` |
| `SocialService` | Partial | `GetPlayersByPartyId` and `GetPartyAsync` answer that there are [no parties](../design/teleports.md). Invitations, calls, events and the self view are not built |
| `ExperienceInviteOptions` | Not built | Keeps its properties |
| `AnalyticsService` | Not built | The events of `LogCustomEvent`, `LogEconomyEvent`, `LogFunnelStepEvent` and their kin have nowhere to go |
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
| `FriendPages`, `BanHistoryPages`, `InventoryPages`, `CatalogPages`, `OutfitPages` | Platform | What calls to the platform give. [Those calls](players.md#players) fail |

## Buying

With the [Purchases row](index.md#less-common), none of it built.

| Class | State | Notes |
|---|---|---|
| `MarketplaceService` | Not built | But for [what is known of an asset](assets.md#by-id-in-a-running-game) |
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
