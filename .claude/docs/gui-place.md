# The GUI place

`fixtures/places/06-gui/Gui.rbxlx` is the Baseplate with a gallery of GUI elements in `StarterGui`, and a few parts with GUIs on them in `Workspace.WorldGuis`. `placewright.toml` beside it names the place, and `assets/` holds its images, all our own. There is no record of what Studio shows yet; [what to compare](#what-to-compare-with-studio) lists what one should settle.

It is laid out for a window of 1600 by 900: the top bar's inset takes 58 pixels, and `Gallery` has the 1600 by 842 below. In a smaller window a script shrinks it to fit.

Paths here start at `PlayerGui`, where the place's `StarterGui` is copied. A page's cards are at `Gallery.Pages.<Page>.<Card>`, and what a card shows is directly in it unless said.

## The ScreenGuis

| Name | What it is |
|---|---|
| `Gallery` | `Backdrop`, `NavBar` and `Pages`. `NavBar.NavText`, `NavImages`, `NavLayout`, `NavContainers`, `NavInteraction`, `NavWorld` and `NavFonts` switch the page, and so do the keys 1 to 7, except while typing. The file has `Text` showing |
| `GlobalZIndex` | `ZIndexBehavior` `Global`; lies over the Layout page's `ZOrder.GlobalSlot` |
| `OrderLow`, `OrderHigh` | `DisplayOrder` 5 and 6; lie over the Containers page's `Orders.OrderSlot` |
| `MustNotShow` | `Enabled` off, with a red label that must never be seen |
| `TopBar` | `ScreenInsets` `DeviceSafeInsets`, as `IgnoreGuiInset` sets: a strip along the window's top edge and a badge in the top 58 pixels |
| `SpawnCounter` | The same insets and `ResetOnSpawn` off: `SpawnLabel` counts the character's spawns. Every other one starts afresh at a spawn |

The three that lie over a page have `Enabled` off in the file, and a script shows each with its page.

## The pages

### Text

| Card | Holds |
|---|---|
| `Sizes` | `TextSize` 12, 16, 20, 28 and 40 |
| `Fitting` | `TextScaled` on a word and on a sentence, and `TextWrapped` |
| `Alignment` | The nine pairs of `TextXAlignment` and `TextYAlignment`, `AlignLeftTop` to `AlignRightBottom` |
| `Colour` | `TextColor3`, `TextTransparency`, a background, `TextStrokeTransparency` 0 and 0.5, `UIStroke` 2 and 4 thick, `UIGradient`, and a gradient with a stroke |
| `Rich` | `RichText`: `b`, `i`, `u`, `s`, `font` with `color`, `size`, `face`, `family`, `weight` and `transparency`, `stroke`, `mark`, `uc`, `sc`, `br`, nested tags and escapes |
| `Truncate` | `TextTruncate` `None`, `AtEnd` and `SplitWord` on one long line |
| `Lines` | `LineHeight` 1 and 1.6, and `MaxVisibleGraphemes` 11 |
| `Automatic` | `AutomaticSize` `X` on four chips in a row that wraps, and `Y` on a wrapped label |
| `FontNames` | 24 font families, each name in its own face |
| `Weights` | Montserrat at the nine weights, and six italics |
| `Languages` | Accented Latin, Greek, Cyrillic and symbols, in Roboto |

### Images

| Card | Holds |
|---|---|
| `ScaleTypes` | A wide and a tall picture, each with `Stretch`, `Fit` and `Crop` |
| `Slices` | One panel with `Slice` at three sizes, and with `SliceScale` 2; `SliceCenter` is 16, 16 to 32, 32 |
| `Tiles` | `Tile` with `TileSize` in pixels and in scale |
| `Tints` | `ImageColor3` and `ImageTransparency`, alone and together |
| `Sprites` | The whole sheet, and eight of its cells through `ImageRectOffset` and `ImageRectSize` |
| `Resample` | A 16 pixel image at 150 with `ResampleMode` `Default` and `Pixelated` |
| `Shapes` | Two rotated images, one with rounded corners, and one cut to a circle with a stroke |
| `Buttons` | `PictureButton`, an `ImageButton` with a hover and a pressed image, and a picture tinted and one faded by a `UIGradient` |

### Layout

| Card | Holds |
|---|---|
| `Placing`, `Anchors`, `Rotations` | Offset, scale and both together; nine anchor points; a turned frame in a turned frame, and turned text |
| `ZOrder` | One arrangement under `Sibling` and under `Global`: the yellow child has `ZIndex` 10 in a parent of 1, so it is under the pink frame of 2 in the first and over it in the second |
| `Clipping` | The same child in a frame with `ClipsDescendants` on and off, and `HiddenBox`, red and not `Visible` |
| `Borders` | `BorderSizePixel` 6 with each `BorderMode`, and 1 |
| `Relative`, `AutoSizes` | Each `SizeConstraint` on one `Size`; `AutomaticSize` `XY` round a list, and `X` and `Y` on text |
| `Lists` | `UIListLayout` down and centred, across to the right and bottom, and with `Wraps`. The first list's items are stored in the reverse of their `LayoutOrder` |
| `Flex` | `HorizontalFlex` `SpaceBetween`, `SpaceAround`, `SpaceEvenly` and `Fill`, and `UIFlexItem` with `Grow` and with `Custom` ratios |
| `Grids`, `Tables` | `UIGridLayout` at most 4 across; `UITableLayout` filling its space |
| `Paging` | `UIPageLayout` with three slides; `PreviousSlide` and `NextSlide` turn it and `SlideLabel` tells which shows |
| `Paddings` | `UIPadding` with four different sides |
| `Constraints` | `UIAspectRatioConstraint` with each `AspectType`, `UISizeConstraint` at most and at least, and `UITextSizeConstraint` beside scaled text without one |
| `Scales`, `Corners` | `UIScale` 0.6, 1 and 1.5; `UICorner` in pixels, in scale, and with four that differ |
| `Strokes` | `UIStroke` 1, 2, 4 and 8 thick, each `LineJoinMode`, half clear, with a gradient, at each `BorderStrokePosition`, and on text |
| `Gradients` | `UIGradient` with two and four colours, turned 45 and 90, with a clear middle over stripes, and with an `Offset` |

### Containers

| Card | Holds |
|---|---|
| `ScrollDown` | `VerticalScroller`: twelve rows on a canvas 632 high |
| `ScrollBoth` | `BothScroller`: 35 tiles on a canvas of 708 by 508 |
| `ScrollGrowing` | `GrowingScroller`: a list under `AutomaticCanvasSize`. `AddItemButton` adds a clone of an item, and `ItemCount` counts them |
| `ScrollAcross` | `AcrossScroller`: `ScrollStartButton` and `ScrollEndButton` set `CanvasPosition`, `ScrollLockButton` turns `ScrollingEnabled` off and on, and `ScrollReadout` tells the position |
| `Groups` | Three overlapping frames over stripes: each half clear in a `Frame`, so they show through each other; in a `CanvasGroup` with `GroupTransparency` 0.5, so they do not; and in one with `GroupColor3` and a `UICorner` that cuts what is in it |
| `Folders` | Two labels placed against the frame round their folders, one of them two folders deep |
| `Orders` | `SwapOrderButton` swaps the `DisplayOrder` of `OrderLow` and `OrderHigh`; `OrderLabel` tells which is on top |
| `Notes` | What the other ScreenGuis should do |

### Interaction

| Card | What its script does |
|---|---|
| `Counter` | `CounterButton` counts `MouseButton1Click` in `CounterLabel`, `ActivatedButton` counts `Activated` in `ActivatedLabel` |
| `Hover` | `HoverPanel` lights up between `MouseEnter` and `MouseLeave`; `HoverLabel` and `HoverCount` tell |
| `Input` | `InputLabel` and `InputKind` tell what began or ended on `InputPad` |
| `Flags` | `FlagsLabel` names the button last activated of `AutoColorOn`, `AutoColorOff`, `PassiveButton` (`Active` off) and `UnselectableButton` |
| `Toggle` | `ToggleButton` shows and hides `TogglePanel`; `ToggleState` tells |
| `Tabs` | `TabA`, `TabB` and `TabC` show `PanelA`, `PanelB` or `PanelC` |
| `Slider` | `SliderTrack.SliderKnob` is dragged with the mouse, and `SliderValue` tells 0 to 100 |
| `Health` | `HurtButton` and `HealButton` change the health by 25; `HealthBar.HealthFill` follows with a tween |
| `Typing` | `EchoBox` (`ClearTextOnFocus` on), `KeepBox` (off) and `NoteBox` (`MultiLine`) are echoed in `EchoLabel`, `KeepLabel` and `NoteLabel` as they are typed in; `FocusLabel` tells which lost the focus and whether by Enter |
| `Tweens` | `TweenButton` plays tweens of position, size, colour, transparency and rotation, each with its own easing, there and back; `TweenState` tells |
| `Tips` | The page's `Tooltip` follows the pointer over `TooltipTarget` |
| `DialogCard` | `OpenDialogButton` shows the page's `DialogBackdrop`, whose `Dialog.DialogConfirm` and `Dialog.DialogCancel` close it; `DialogResult` tells how |
| `Absolute` | `AbsoluteLabel` tells the `AbsolutePosition`, `AbsoluteSize` and `AbsoluteRotation` of `AbsoluteArea.AbsoluteSample`; `TurnButton` turns it by 15 |
| `Runtime` | Fills `RuntimeRow` with `Made1` to `Made6` through `Instance.new`, setting `Font` and `CornerRadius`. `CoreGuiLabel` tells whether `SetCoreGuiEnabled` worked, which turns off the player list, chat and backpack |

### World

The page is a card, `WorldInfo`, whose `WorldCount` counts every press in the world; the rest is clear, without a backdrop. The parts are in `Workspace.WorldGuis`, all in front of a character that spawns looking towards -Z:

| Part | Holds |
|---|---|
| `Board` | `BoardGui` on its back face, 50 pixels a stud: a title, a picture, a scrolling list and `BoardPanel.BoardButton` |
| `Kiosk` | Turned by 40 degrees. `KioskGui` on its left face with a fixed canvas of 250 by 300 and `KioskPanel.KioskButton`; `KioskSign` on its back face, text with no panel |
| `PixelPost` | `PixelBillboard`, 170 by 100 pixels at any distance, with an image and `PixelPanel.PixelButton` |
| `StudPost` | `StudBillboard`, 5 by 2.5 studs, so it shrinks with distance |
| `HiddenPost` | Behind `Wall`; `TopBillboard` is `AlwaysOnTop`, so it shows all the same |
| `FarPost` | `FarBillboard` with `MaxDistance` 40: hidden from the spawn, and there on walking nearer |

### Fonts

A row for each of 42 families, in three columns by name: the 41 that the public page of the `Font` data type names, and `GothamSSm`. That page leaves Gotham out, and the page of `Enum.Font` says its Gotham items are removed and map to Montserrat. A row is `FontColumn<1 to 3>.Family<Name>`, as `FontColumn3.FamilyRoboto`, and holds:

| Label | Shows |
|---|---|
| `FamilyName` | The family's name, in Builder Sans |
| `Sample` | A line in the family at weight 400 |
| `BoldSample` | "Bold" at 700, for the 22 families with a bold besides their regular. Comic Neue Angular has a bold alone, so no second sample |
| `ItalicSample` | "Italic" at 400, for the 11 whose published typeface has an italic. The public page names one only for Source Sans Pro |

Press Start 2P is at `TextSize` 11 and Michroma at 15, being wide; the rest are at 18.

## The images

Each is `assets/<id>.png`.

| Id | Image |
|---|---|
| 900060000000001 | Star, white with grey facets, 128 square |
| 900060000000002 | Gear, blue, 128 square |
| 900060000000003 | Panel to slice, 48 square |
| 900060000000004 | Sheet of sixteen icons, 256 square, each 64 |
| 900060000000005 | Tile that meets itself, 64 square |
| 900060000000006 | Hills at sunset, 320 by 180 |
| 900060000000007 | Peaks at night, 180 by 320 |
| 900060000000008, 9 and 10 | Button at rest, under the pointer and pressed, 240 by 80 |
| 900060000000011 | Mushroom, 16 square |

They are not on Roblox, so Studio shows none of them: a comparison of the Images page needs the files uploaded and the ids changed in a copy.

## What to compare with Studio

- Where the text lies: line heights, the size `TextScaled` picks, where lines wrap and where `TextTruncate` cuts.
- How wide each of the 42 families sets its line, which weights are drawn as another, and which families have an italic of their own.
- How far a border, and a `UIStroke` in each mode and position, reaches past its frame.
- `UITableLayout` with both fills on, and `UIFlexItem` ratios.
- Whether `PassiveButton`, with `Active` off, ever fires `Activated`.
- What `InputBegan` and `InputEnded` tell for the pointer entering, pressing and leaving.
- Whether both slots and their overlays still agree in a window that makes the gallery shrink.
- The scroll bars: their look, whether they take room from the canvas, and what the wheel does on `BothScroller`.
- How bright GUIs in the world are, and which of two overlapping billboards is in front.
