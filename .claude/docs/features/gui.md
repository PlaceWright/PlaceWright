# GUI

The detail of the GUI row of the [feature list](index.md). How it is built is in [the interface design](../design/gui.md) and [text](../design/text.md); [the GUI place](../gui-place.md) and [the viewports place](../viewports-place.md) show it.

Each line is Built, Partial or Not built, as in the feature list. The lists hold the properties, methods and events that the public class pages give, without the deprecated ones except where a place is likely to hold them. None of it has been compared with Studio.

## Classes

| Class | Status | Note |
|---|---|---|
| `ScreenGui`, `SurfaceGui`, `BillboardGui` | Built | |
| `Frame`, `TextLabel`, `TextButton`, `ImageLabel`, `ImageButton` | Built | |
| `TextBox` | Built | With the system's [clipboard](../design/gui.md#the-clipboard), [input methods](../design/gui.md#input-methods) and [on-screen keyboard](../design/gui.md#the-on-screen-keyboard) |
| `ScrollingFrame`, `CanvasGroup` | Built | |
| `UIListLayout`, `UIGridLayout`, `UITableLayout`, `UIPageLayout` | Built | |
| `UIPadding`, `UIScale`, `UICorner`, `UIFlexItem` | Built | |
| `UIAspectRatioConstraint`, `UISizeConstraint`, `UITextSizeConstraint` | Built | |
| `UIStroke`, `UIGradient`, `UIShadow` | Built | |
| `PlayerGui`, `StarterGui`, `GuiService` | Built | [Below](#services) |
| `ViewportFrame` | Built | [Its members](#viewportframe) |
| `UIDragDetector` | Built | [Its members](#dragging) |
| `StyleSheet`, `StyleRule`, `StyleLink`, `StyleDerive`, `StyleQuery` | Built | [Its members](#styles) |
| `Path2D` | Built | [Its members](#path2d) |
| `VideoFrame` | Built | [Its members](#videoframe) |
| `VideoPlayer`, `VideoDisplay` | Built | [Their members](#videoplayer-and-videodisplay) |
| `AdGui` | Built | There are no ads: it shows its `FallbackImage`, or nothing. `Status` stays `Inactive` and `OnAdEvent` is never called |
| `ClickDetector`, `ProximityPrompt`, `DragDetector` | Built | [Their own list](interaction.md) |

## Every GUI object

`GuiObject`, with what it takes from `GuiBase2d`.

| Property | Status | Note |
|---|---|---|
| `Position`, `Size`, `AnchorPoint`, `Rotation`, `SizeConstraint` | Built | A negative `Size` goes left or up, as in Studio |
| `AutomaticSize`, `LayoutOrder` | Built | |
| `Visible`, `ZIndex`, `ClipsDescendants` | Built | |
| `BackgroundColor3`, `BackgroundTransparency` | Built | |
| `BorderColor3`, `BorderSizePixel`, `BorderMode` | Built | |
| `Active`, `Interactable` | Built | [What each stops](../design/gui.md#input), for the mouse and for a finger |
| `AbsolutePosition`, `AbsoluteSize`, `AbsoluteRotation` | Built | Worked out when read |
| `GuiState` | Built | |
| `InputSink`, `Draggable` | Built | `Draggable` needs `Active`, and [some things over it stop a drag](../design/gui.md#dragging) |
| `Selectable`, `SelectionOrder`, `SelectionImageObject`, `SelectionGroup`, `NextSelectionUp`, `NextSelectionDown`, `NextSelectionLeft`, `NextSelectionRight`, the four `SelectionBehavior` properties | Built | |
| `AutoLocalize`, `RootLocalizationTable` | Built | [How](../design/localization.md#the-interface) |

| Event or method | Status | Note |
|---|---|---|
| `InputBegan`, `InputChanged`, `InputEnded` | Built | For the mouse and fingers, with [small differences](../design/known-gaps.md) for a finger that slides and for the wheel |
| `MouseEnter`, `MouseLeave`, `MouseMoved`, `MouseWheelForward`, `MouseWheelBackward` | Built | |
| `TweenPosition`, `TweenSize`, `TweenSizeAndPosition` | Built | See [tweens](../design/tweens.md) |
| `TouchTap`, `TouchPan`, `TouchPinch`, `TouchRotate`, `TouchSwipe`, `TouchLongPress` | Built | |
| `SelectionGained`, `SelectionLost`, `SelectionChanged` | Built | |
| `DragBegin`, `DragStopped` | Built | Of `Draggable` |
| `GetStyled`, `GetStyledPropertyChangedSignal`, `StyledPropertiesChanged` | Built | |

## Frames

| Property | Status | Note |
|---|---|---|
| `Frame.Style`, `GuiButton.Style` | Built | Every one, drawn by us and not with Roblox's pictures |
| `CanvasGroup.GroupColor3`, `GroupTransparency` | Built | |

`ScrollingFrame`:

| Property | Status | Note |
|---|---|---|
| `CanvasSize`, `AutomaticCanvasSize`, `CanvasPosition` | Built | |
| `AbsoluteCanvasSize`, `AbsoluteWindowSize` | Built | |
| `ScrollingDirection`, `ScrollingEnabled` | Built | |
| `ScrollBarThickness`, `ScrollBarImageColor3`, `ScrollBarImageTransparency` | Built | |
| `VerticalScrollBarPosition`, `VerticalScrollBarInset`, `HorizontalScrollBarInset` | Built | |
| `TopImage`, `MidImage`, `BottomImage`, and their `Content` forms | Built | Those of a new one are our own plain thumb |
| `ElasticBehavior` | Built | For a finger |
| `GetScrollVelocity`, `ResetScrollVelocity` | Built | |

## Text

`TextLabel`, `TextButton` and `TextBox`.

| Property | Status | Note |
|---|---|---|
| `Text`, `ContentText`, `RichText` | Built | Every tag of the public guide. [Emoji](../design/text.md#emoji) on Android alone |
| `FontFace`, `Font` | Partial | Every font Roblox names, each drawn with [an open font](../design/text.md#the-families). Characters of other scripts are drawn with [the system's fonts](../design/text.md#characters-our-fonts-lack), so they look a little different from one device to another |
| `TextSize`, `TextScaled`, `TextWrapped`, `LineHeight` | Built | The older names `FontSize` and `TextWrap` too. `TextScaled` [sets `TextWrapped`](../design/values-and-class-data.md#linked-properties) |
| `TextXAlignment`, `TextYAlignment`, `TextDirection`, `TextTruncate` | Built | |
| `MaxVisibleGraphemes` | Built | |
| `TextColor3`, `TextTransparency`, `TextStrokeColor3`, `TextStrokeTransparency` | Built | |
| `TextBounds`, `TextFits` | Built | |
| `OpenTypeFeatures` | Built | [Which](../design/text.md#opentype-features) |
| `OpenTypeFeaturesError` | Built | |
| `LocalizedText` | Built | |

`TextBox` besides:

| Member | Status | Note |
|---|---|---|
| `PlaceholderText`, `PlaceholderColor3` | Built | |
| `MultiLine`, `ClearTextOnFocus`, `TextEditable` | Built | |
| `CursorPosition`, `SelectionStart` | Built | |
| `CaptureFocus`, `ReleaseFocus`, `IsFocused` | Built | |
| `Focused`, `FocusLost` | Built | |
| `ShowNativeInput` | Partial | [Changes nothing](../design/gui.md#the-on-screen-keyboard) |
| `ReturnPressedFromOnScreenKeyboard` | Built | |
| `TextInputType`, `ReturnKeyType` | Partial | In a browser and on Android; a password is drawn as it is. Not for a game's scripts |

## Images

`ImageLabel` and `ImageButton`.

| Property | Status | Note |
|---|---|---|
| `Image`, `ImageContent` | Built | From the pack, or an [`EditableImage`](parts.md#editableimage) |
| `ImageColor3`, `ImageTransparency` | Built | |
| `ScaleType` with `SliceCenter`, `SliceScale` and `TileSize` | Built | All five |
| `ImageRectOffset`, `ImageRectSize`, `ResampleMode` | Built | |
| `HoverImage`, `PressedImage`, and their `Content` forms | Built | `ImageButton` |
| `IsLoaded` | Built | |

## Buttons

| Member | Status | Note |
|---|---|---|
| `AutoButtonColor`, `Modal` | Built | |
| `Selected` | Built | |
| `HoverHapticEffect`, `PressHapticEffect` | Built | On gamepads |
| `Activated` | Built | With the count of clicks: 0 for the first, 1 for a second soon after |
| `MouseButton1Click`, `MouseButton1Down`, `MouseButton1Up` | Built | |
| `MouseButton2Click`, `MouseButton2Down`, `MouseButton2Up` | Built | |
| `SecondaryActivated` | Built | |

## Where interfaces lie

| Property | Status | Note |
|---|---|---|
| `Enabled`, `ResetOnSpawn`, `ZIndexBehavior` | Built | |
| `ScreenGui.DisplayOrder`, `IgnoreGuiInset` | Built | |
| `ScreenGui.ScreenInsets` | Built | They differ on a phone with a camera in its screen: only `None` goes beside it. Elsewhere `DeviceSafeInsets` and `None` are alike |
| `ClipToDeviceSafeArea`, `SafeAreaCompatibility` | Partial | Kept, and neither changes anything: on a phone with a camera in its screen, what reaches beside it is shown there, and a background that fills the safe area ends at it |
| `SurfaceGui` and `BillboardGui`: `Adornee`, `Active`, `AlwaysOnTop`, `Brightness`, `LightInfluence`, `MaxDistance`, `ClipsDescendants` | Built | |
| `SurfaceGui`: `Face`, `CanvasSize`, `SizingMode`, `PixelsPerStud`, `ZOffset` | Built | |
| `SurfaceGui.ToolPunchThroughDistance` | Built | |
| `BillboardGui`: `Size`, `SizeOffset`, `StudsOffset`, `StudsOffsetWorldSpace`, `ExtentsOffset`, `ExtentsOffsetWorldSpace` | Built | |
| `BillboardGui`: `DistanceLowerLimit`, `DistanceUpperLimit`, `PlayerToHideFrom` | Built | |
| `BillboardGui.DistanceStep` | Built | |
| `BillboardGui.CurrentDistance` | Built | |
| `GetGuiObjectsAtPosition` | Built | Of a `ScreenGui`, a `SurfaceGui` and a `BillboardGui` |

## Layouts, constraints and components

| Class and properties | Status | Note |
|---|---|---|
| `UIListLayout`: `FillDirection`, `HorizontalAlignment`, `VerticalAlignment`, `SortOrder`, `Padding`, `Wraps`, `HorizontalFlex`, `VerticalFlex`, `ItemLineAlignment` | Built | |
| `UIGridLayout`: `CellSize`, `CellPadding`, `FillDirectionMaxCells`, `StartCorner`, and the four it shares with a list | Built | |
| `UITableLayout`: `Padding`, `FillEmptySpaceColumns`, `FillEmptySpaceRows`, `MajorAxis` | Built | |
| `UIPageLayout`: `Animated`, `Circular`, `Padding`, `TweenTime`, `EasingStyle`, `EasingDirection`, `CurrentPage`, `ScrollWheelInputEnabled` | Built | |
| `UIPageLayout`: `TouchInputEnabled` | Built | |
| `UIPageLayout`: `GamepadInputEnabled` | Built | L1 and R1 turn a page |
| `UIPageLayout`: `Next`, `Previous`, `JumpTo`, `JumpToIndex`, `PageEnter`, `PageLeave`, `Stopped` | Built | |
| `AbsoluteContentSize`, `AbsoluteCellSize`, `AbsoluteCellCount`, `ApplyLayout` | Built | |
| `SetCustomSortFunction`, with `SortOrder` `Custom` | Built | Sorted when a child comes and on `ApplyLayout`, as in Studio |
| `UIFlexItem`: `FlexMode`, `GrowRatio`, `ShrinkRatio`, `ItemLineAlignment` | Built | |
| `UIPadding`: its four sides | Built | |
| `UIScale.Scale` | Built | |
| `UIAspectRatioConstraint`: `AspectRatio`, `AspectType`, `DominantAxis` | Built | |
| `UISizeConstraint`: `MinSize`, `MaxSize` | Built | |
| `UITextSizeConstraint`: `MinTextSize`, `MaxTextSize` | Built | |
| `UICorner`: `CornerRadius` and its four corners | Built | |
| `UIStroke`: `Color`, `Thickness`, `Transparency`, `Enabled`, `ApplyStrokeMode`, `BorderStrokePosition`, `BorderOffset`, `StrokeSizingMode`, `LineJoinMode`, `ZIndex` | Built | |
| `UIGradient`: `Color`, `Transparency`, `Rotation`, `Offset`, `Scale`, `TileMode`, `Type`, `Enabled` | Built | |
| `UIShadow`: every property | Built | On a box or on text, with a `UIGradient` in it |

## ViewportFrame

| Property | Status | Note |
|---|---|---|
| `CurrentCamera` | Built | Its `CFrame` and field of view cross to clients, as a camera itself does not |
| `Ambient`, `LightColor`, `LightDirection` | Built | |
| `IsMirrored` | Platform | Refused to scripts, as Roblox does |
| `ImageColor3`, `ImageTransparency` | Built | With a corner, a stroke, a gradient, a turn and clipping, as an image |

- It shows every part in it, a mesh, a union, a dressed character and what is in a model or a `WorldModel` among them, with their materials, decals and textures.
- A `Sky` in it is what shiny things mirror. It is not itself shown, as Roblox documents.
- An `Animator` in a `WorldModel` in it moves its rig, with what is welded to it. Nothing in it is simulated.
- Particles, beams, trails, lights, terrain, highlights and interfaces in it are not shown. Roblox documents that only parts and what is on them are.
- It works on a `SurfaceGui` and a `BillboardGui` as on a screen.

## VideoFrame

| Member | Status | Note |
|---|---|---|
| `Video`, `VideoContent` | Built | A [WebM file](../design/video.md#the-file) of the game's own. Not a `VideoCapture`, which is in the platform's gallery |
| `Playing`, `Looped`, `TimePosition`, `Volume` | Built | |
| `IsLoaded`, `TimeLength`, `Resolution` | Built | |
| `RollOffMode`, `RollOffMinDistance`, `RollOffMaxDistance` | Built | On a `SurfaceGui` on a part |
| `Play`, `Pause` | Built | Setting `Playing` does the same |
| `Loaded`, `Played`, `Paused`, `Ended`, `DidLoop` | Built | |

## VideoPlayer and VideoDisplay

How they behave, and how that was measured, is in [the design](../design/video.md#a-videoplayer).

| Member | Status | Note |
|---|---|---|
| `VideoPlayer`: `VideoContent`, `IsLoaded`, `IsPlaying`, `Looping`, `PlaybackSpeed`, `TimeLength`, `TimePosition`, `Resolution`, `Volume` | Built | The files of a [`VideoFrame`](#videoframe) |
| `Play`, `Pause`, `LoadAsync`, `Unload` | Built | |
| `DidEnd`, `DidLoop`, `PlayFailed` | Built | |
| `InternalVideoUsage`, `MaximumResolution` | Platform | Raise an error, as there: no script may use them |
| `VideoDisplay`: `ScaleType`, `ResampleMode`, `VideoColor3`, `VideoTransparency`, `VideoRectOffset`, `VideoRectSize` | Built | On a `ScreenGui`, a `SurfaceGui` and a `BillboardGui` |
| `TileSize` | Built | Changes nothing, as there |
| `GetConnectedWires`, `GetInputPins`, `GetOutputPins`, `WiringChanged` of both | Built | |

## Dragging

| Member of `UIDragDetector` | Status | Note |
|---|---|---|
| `Enabled`, `DragStyle`, `DragAxis`, `DragRelativity`, `DragSpace`, `ReferenceUIInstance` | Built | |
| `ResponseStyle`, `BoundingBehavior`, `BoundingUI`, `MinDragTranslation`, `MaxDragTranslation`, `MinDragAngle`, `MaxDragAngle`, `SelectionModeDragSpeed`, `SelectionModeRotateSpeed`, `UIDragSpeedAxisMapping` | Built | |
| `DragUDim2`, `DragRotation` | Built | |
| `CursorIcon`, `ActivatedCursorIcon`, and their `Content` forms | Built | In place of the `MouseIcon` |
| Dragging what is selected with a gamepad or keys | Built | |
| `DragStart`, `DragContinue`, `DragEnd` | Built | |
| `AddConstraintFunction`, `SetDragStyleFunction`, `GetReferencePosition`, `GetReferenceRotation` | Built | A function that waits gives nothing |

## Path2D

| Member | Status | Note |
|---|---|---|
| `Closed`, `Color3`, `Thickness`, `Visible`, `ZIndex` | Built | |
| The control points and their tangents | Built | Read from a file and written as Studio stores them |
| `GetControlPoint`, `GetControlPoints`, `SetControlPoints`, `InsertControlPoint`, `RemoveControlPoint`, `UpdateControlPoint`, `GetMaxControlPoints`, `GetLength`, `GetBoundingRect`, `GetPositionOnCurve`, `GetPositionOnCurveArcLength`, `GetTangentOnCurve`, `GetTangentOnCurveArcLength`, `ControlPointChanged` | Built | |

## Styles

| Member | Status | Note |
|---|---|---|
| `StyleLink.StyleSheet`, `StyleDerive.StyleSheet`, `StyleDerive.Priority` | Built | |
| `StyleRule.Selector`: classes, tags, names, states, queries, `>`, `>>`, `::` and lists | Built | |
| `StyleRule.Priority`, the properties of a rule, rules in rules, components made by `::` | Built | |
| Tokens: attributes of a sheet or a rule, named with `$` | Built | |
| `StyleQuery` and its conditions, `MinAspectRatio` and `MaxAspectRatio` among them | Built | |
| `StyleRule.SelectorError`, `StyleQuery.IsActive` | Built | |
| `StyleRule:SetProperty`, `SetProperties`, `GetProperty`, `GetProperties` | Built | |
| `GetStyleRules`, `SetStyleRules`, `InsertStyleRule`, `StyleRulesChanged`, `StyleSheet:SetDerives`, `GetDerives` | Built | |
| `StyleQuery:SetCondition`, `SetConditions`, `GetCondition`, `GetConditions` | Built | |
| `GetPropertyResolved`, `GetPropertiesResolved` | Platform | Refused to scripts, as Roblox does |
| Transitions: a property's own, the default and tokens | Built | |
| `StyleRule:SetPropertyTransition`, `SetPropertyTransitions`, `GetPropertyTransitions`, `SetDefaultPropertyTransition`, `GetDefaultPropertyTransition` | Built | |

## Services

| Member | Status | Note |
|---|---|---|
| `StarterGui` copied to `PlayerGui` | Built | |
| `StarterGui:SetCoreGuiEnabled`, `GetCoreGuiEnabled`, `SetCore`, `GetCore` | Built | [Each by name](services.md) |
| `CoreGuiConfiguration`, `PlayerListConfiguration` | Built | [The list of players](services.md#startergui-and-playergui), opened and taken away |
| `StarterGui.ScreenOrientation` | Built | What `PlayerGui`'s follows until it is set |
| `StarterGui.ShowDevelopmentGui` | Built | Kept. It hides `StarterGui` in Studio's edit view and changes nothing in a game |
| `StarterGui.VirtualCursorMode` | Built | [The gamepad's pointer](input.md#gamepadservice). A script may not set it, as in Roblox |
| `StarterGui.ProcessUserInput` | Platform | Refused to scripts, as Roblox does |
| `PlayerGui:GetGuiObjectsAtPosition` | Built | |
| `PlayerGui.ScreenOrientation` | Built | A phone is held that way in the Android app, and in a browser while the page fills the screen, where the browser can. `Sensor` is landscape unless the [project](../packager.md#the-project-file) turns that off |
| `PlayerGui`: `CurrentScreenOrientation`, `SelectionImageObject` | Built | |
| `PlayerGui`: `SetTopbarTransparency`, `GetTopbarTransparency`, `TopbarTransparencyChangedSignal` | Built | Kept and told. The bar is always clear |
| `GuiService:GetGuiInset` | Built | 58 pixels at the top |
| The rest of `GuiService` | Built | [Its list](input.md#guiservice) |
| `UserInputService`: `GetFocusedTextBox`, `TextBoxFocused`, `TextBoxFocusReleased` | Built | |
| `TextService:GetTextSize` | Built | |
| `TextService`: `GetTextBoundsAsync`, `GetFamilyInfoAsync`, `FilterStringAsync` | Built | [Every member](services.md#textservice) |

The list of players, the tool bar and the health bar are default scripts; the [chat](chat.md) and the menu are [the engine's](../design/core-menu.md).

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `GuiBase`, `LayerCollector`, `SurfaceGuiBase`, `BasePlayerGui`, `GuiLabel` | Built | What interfaces are, for `IsA` |
| `UIBase`, `UIComponent`, `UIConstraint`, `UILayout`, `UIGridStyleLayout`, `StyleBase` | Built | |
| `GuiMain` | Built | The older name of `ScreenGui` |

## Not built

Each loads, replicates and keeps its properties, and shows nothing.

| Class | What it is |
|---|---|
| `Message`, `Hint` | A text over the whole screen, and in a bar at its top. Deprecated |
| `Dialog`, `DialogChoice` | A talk with a character, by choices |
| `InputActionLabel` | Shows the key or button of an `InputAction` |
| `UIBlur` | Blurs what is behind an object |
| `ParticleEmitter2D` | Particles in the interface |
| `VideoSampler`, `VideoService` | The pictures of a video, read by a script |
