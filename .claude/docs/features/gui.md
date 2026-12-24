# GUI

The detail of the GUI row of the [feature list](index.md). How it is built is in [the interface design](../design/gui.md) and [text](../design/text.md); [the GUI place](../gui-place.md) shows it.

Each line is Built, Partial or Not built, as in the feature list. The lists hold the properties, methods and events that the public class pages give, without the deprecated ones except where a place is likely to hold them. None of it has been compared with Studio.

## Classes

| Class | Status | Note |
|---|---|---|
| `ScreenGui`, `SurfaceGui`, `BillboardGui` | Built | |
| `Frame`, `TextLabel`, `TextButton`, `ImageLabel`, `ImageButton` | Built | |
| `TextBox` | Partial | A phone's keyboard in a browser; no input method editor on a desktop, a clipboard of its own |
| `ScrollingFrame` | Partial | Its bars are plain thumbs, not images |
| `CanvasGroup` | Partial | A turned one does not turn its rounded corners |
| `UIListLayout`, `UIGridLayout`, `UITableLayout` | Built | |
| `UIPageLayout` | Partial | Not turned by a gamepad |
| `UIPadding`, `UIScale`, `UICorner`, `UIFlexItem` | Built | |
| `UIAspectRatioConstraint`, `UISizeConstraint`, `UITextSizeConstraint` | Built | |
| `UIStroke` | Partial | `ZIndex` is ignored; on text, every corner is round |
| `UIGradient` | Partial | Linear only |
| `PlayerGui`, `StarterGui`, `GuiService` | Partial | See below |
| `ViewportFrame`, `VideoFrame` | Not built | Laid out as a frame; nothing is shown in it |
| `UIDragDetector`, `UIContainerQuery`, `StyleSheet`, `StyleRule`, `StyleLink` | Not built | |
| `Path2D` | Not built | |
| `AdGui` | Not built | |
| `ClickDetector`, `ProximityPrompt`, `DragDetector` | Not built | |

## Every GUI object

`GuiObject`, with what it takes from `GuiBase2d`.

| Property | Status | Note |
|---|---|---|
| `Position`, `Size`, `AnchorPoint`, `Rotation`, `SizeConstraint` | Built | |
| `AutomaticSize`, `LayoutOrder` | Built | |
| `Visible`, `ZIndex`, `ClipsDescendants` | Built | |
| `BackgroundColor3`, `BackgroundTransparency` | Built | |
| `BorderColor3`, `BorderSizePixel`, `BorderMode` | Built | |
| `Active`, `Interactable` | Built | |
| `AbsolutePosition`, `AbsoluteSize`, `AbsoluteRotation` | Built | Worked out when read |
| `GuiState` | Not built | |
| `InputSink` | Not built | `Active` alone decides |
| `Draggable` | Not built | Deprecated |
| `Selectable`, `SelectionOrder`, `SelectionImageObject`, `SelectionGroup`, `NextSelectionUp`, `NextSelectionDown`, `NextSelectionLeft`, `NextSelectionRight`, the four `SelectionBehavior` properties | Built | |
| `AutoLocalize`, `RootLocalizationTable` | Not built | |

| Event or method | Status | Note |
|---|---|---|
| `InputBegan`, `InputChanged`, `InputEnded` | Built | For the mouse and fingers |
| `MouseEnter`, `MouseLeave`, `MouseMoved`, `MouseWheelForward`, `MouseWheelBackward` | Built | |
| `TweenPosition`, `TweenSize`, `TweenSizeAndPosition` | Built | See [tweens](../design/tweens.md) |
| `TouchTap`, `TouchPan`, `TouchPinch`, `TouchRotate`, `TouchSwipe`, `TouchLongPress` | Built | |
| `SelectionGained`, `SelectionLost`, `SelectionChanged` | Built | |

## Frames

| Property | Status | Note |
|---|---|---|
| `Frame.Style`, `GuiButton.Style` | Not built | Only `Custom` is drawn; the others are Roblox's own pictures |
| `CanvasGroup.GroupColor3`, `GroupTransparency` | Built | |

`ScrollingFrame`:

| Property | Status | Note |
|---|---|---|
| `CanvasSize`, `AutomaticCanvasSize`, `CanvasPosition` | Built | |
| `AbsoluteCanvasSize`, `AbsoluteWindowSize` | Built | |
| `ScrollingDirection`, `ScrollingEnabled` | Built | |
| `ScrollBarThickness`, `ScrollBarImageColor3`, `ScrollBarImageTransparency` | Built | |
| `VerticalScrollBarPosition`, `VerticalScrollBarInset`, `HorizontalScrollBarInset` | Built | |
| `TopImage`, `MidImage`, `BottomImage`, and their `Content` forms | Not built | |
| `ElasticBehavior` | Not built | A finger scrolls and the canvas glides on, and stops at its end |

## Text

`TextLabel`, `TextButton` and `TextBox`.

| Property | Status | Note |
|---|---|---|
| `Text`, `ContentText`, `RichText` | Built | Every tag of the public guide |
| `FontFace`, `Font` | Partial | Every font Roblox names, each drawn with [an open font](../design/text.md#the-families). Not a game's own |
| `TextSize`, `TextScaled`, `TextWrapped`, `LineHeight` | Built | |
| `TextXAlignment`, `TextYAlignment`, `TextDirection`, `TextTruncate` | Built | |
| `MaxVisibleGraphemes` | Built | |
| `TextColor3`, `TextTransparency`, `TextStrokeColor3`, `TextStrokeTransparency` | Built | |
| `TextBounds`, `TextFits` | Built | |
| `OpenTypeFeatures`, `OpenTypeFeaturesError` | Not built | |
| `LocalizedText` | Not built | |

`TextBox` besides:

| Member | Status | Note |
|---|---|---|
| `PlaceholderText`, `PlaceholderColor3` | Built | |
| `MultiLine`, `ClearTextOnFocus`, `TextEditable` | Built | |
| `CursorPosition`, `SelectionStart` | Built | |
| `CaptureFocus`, `ReleaseFocus`, `IsFocused` | Built | |
| `Focused`, `FocusLost` | Built | |
| `ShowNativeInput`, `ReturnPressedFromOnScreenKeyboard` | Not built | |

## Images

`ImageLabel` and `ImageButton`.

| Property | Status | Note |
|---|---|---|
| `Image`, `ImageContent` | Built | From the pack, or an [`EditableImage`](parts.md#editableimage) |
| `ImageColor3`, `ImageTransparency` | Built | |
| `ScaleType` with `SliceCenter`, `SliceScale` and `TileSize` | Built | All five |
| `ImageRectOffset`, `ImageRectSize`, `ResampleMode` | Built | |
| `HoverImage`, `PressedImage`, and their `Content` forms | Built | `ImageButton` |
| `IsLoaded` | Not built | Stays false |

## Buttons

| Member | Status | Note |
|---|---|---|
| `AutoButtonColor`, `Modal` | Built | |
| `Selected`, `HoverHapticEffect`, `PressHapticEffect` | Not built | |
| `Activated` | Partial | The click count is always 1 |
| `MouseButton1Click`, `MouseButton1Down`, `MouseButton1Up` | Built | |
| `MouseButton2Click`, `MouseButton2Down`, `MouseButton2Up` | Built | |
| `SecondaryActivated` | Not built | |

## Where interfaces lie

| Property | Status | Note |
|---|---|---|
| `Enabled`, `ResetOnSpawn`, `ZIndexBehavior` | Built | |
| `ScreenGui.DisplayOrder`, `IgnoreGuiInset` | Built | |
| `ScreenGui.ScreenInsets` | Built | There are no notches to keep clear of, so `DeviceSafeInsets` and `None` are alike |
| `ClipToDeviceSafeArea`, `SafeAreaCompatibility` | Not built | |
| `SurfaceGui` and `BillboardGui`: `Adornee`, `Active`, `AlwaysOnTop`, `Brightness`, `LightInfluence`, `MaxDistance`, `ClipsDescendants` | Built | |
| `SurfaceGui`: `Face`, `CanvasSize`, `SizingMode`, `PixelsPerStud`, `ZOffset` | Built | |
| `SurfaceGui.ToolPunchThroughDistance` | Not built | |
| `BillboardGui`: `Size`, `SizeOffset`, `StudsOffset`, `StudsOffsetWorldSpace`, `ExtentsOffset`, `ExtentsOffsetWorldSpace` | Built | |
| `BillboardGui`: `DistanceLowerLimit`, `DistanceUpperLimit`, `PlayerToHideFrom` | Built | |
| `BillboardGui`: `DistanceStep`, `CurrentDistance` | Not built | |

## Layouts, constraints and components

| Class and properties | Status | Note |
|---|---|---|
| `UIListLayout`: `FillDirection`, `HorizontalAlignment`, `VerticalAlignment`, `SortOrder`, `Padding`, `Wraps`, `HorizontalFlex`, `VerticalFlex`, `ItemLineAlignment` | Built | |
| `UIGridLayout`: `CellSize`, `CellPadding`, `FillDirectionMaxCells`, `StartCorner`, and the four it shares with a list | Built | |
| `UITableLayout`: `Padding`, `FillEmptySpaceColumns`, `FillEmptySpaceRows`, `MajorAxis` | Built | |
| `UIPageLayout`: `Animated`, `Circular`, `Padding`, `TweenTime`, `EasingStyle`, `EasingDirection`, `CurrentPage`, `ScrollWheelInputEnabled` | Built | |
| `UIPageLayout`: `TouchInputEnabled` | Built | |
| `UIPageLayout`: `GamepadInputEnabled` | Not built | |
| `UIPageLayout`: `Next`, `Previous`, `JumpTo`, `JumpToIndex`, `PageEnter`, `PageLeave`, `Stopped` | Built | |
| `AbsoluteContentSize`, `AbsoluteCellSize`, `AbsoluteCellCount`, `ApplyLayout` | Built | |
| `UIFlexItem`: `FlexMode`, `GrowRatio`, `ShrinkRatio`, `ItemLineAlignment` | Built | |
| `UIPadding`: its four sides | Built | |
| `UIScale.Scale` | Built | |
| `UIAspectRatioConstraint`: `AspectRatio`, `AspectType`, `DominantAxis` | Built | |
| `UISizeConstraint`: `MinSize`, `MaxSize` | Built | |
| `UITextSizeConstraint`: `MinTextSize`, `MaxTextSize` | Built | |
| `UICorner`: `CornerRadius` and its four corners | Built | |
| `UIStroke`: `Color`, `Thickness`, `Transparency`, `Enabled`, `ApplyStrokeMode`, `BorderStrokePosition`, `BorderOffset`, `StrokeSizingMode` | Built | |
| `UIStroke.LineJoinMode` | Partial | On a box; text is always round |
| `UIStroke.ZIndex` | Not built | |
| `UIGradient`: `Color`, `Transparency`, `Rotation`, `Offset`, `Scale`, `TileMode`, `Enabled` | Built | |
| `UIGradient.Type` | Not built | Every one is drawn linear |

## Services

| Member | Status | Note |
|---|---|---|
| `StarterGui` copied to `PlayerGui` | Built | |
| `StarterGui:SetCoreGuiEnabled`, `GetCoreGuiEnabled` | Partial | `PlayerList` and `Backpack` turn off our [list of players](../design/client-scripts.md#the-list-of-players) and [tool bar](../design/client-scripts.md#the-tool-bar); the rest is remembered |
| `StarterGui:SetCore` | Partial | Accepted, and does nothing |
| `StarterGui:GetCore` | Not built | |
| `StarterGui`: `ScreenOrientation`, `ShowDevelopmentGui`, `VirtualCursorMode` | Not built | |
| `PlayerGui:GetGuiObjectsAtPosition` | Built | |
| `PlayerGui`: `ScreenOrientation`, `CurrentScreenOrientation`, `SelectionImageObject`, `SetTopbarTransparency` | Not built | |
| `GuiService:GetGuiInset` | Built | 58 pixels at the top |
| The rest of `GuiService` | Built | [Its list](input.md#guiservice) |
| `UserInputService`: `GetFocusedTextBox`, `TextBoxFocused`, `TextBoxFocusReleased` | Built | |
| `TextService:GetTextSize` | Built | |
| `TextService`: `GetTextBoundsAsync`, `GetFamilyInfoAsync`, `FilterStringAsync` | Not built | |

There is no core interface: no chat, health bar or menu. The list of players and the tool bar are default scripts.
